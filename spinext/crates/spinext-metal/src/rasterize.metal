// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The rasterize kernels (design/006, "Stage 4"). This source follows the
// header that `spinext_metal::msl::header()` generates from
// `spinext_core::layout`; every layout number below comes from it.
//
// A fill's segments become pieces (R24 to R26: one for each pixel a band
// piece contributes to) and the sorted pieces an entry list, a row table
// and a header:
//
// - `raster_count()` writes each cell run's piece count: a cell run (a
//   `BatchItem`, design/008) is at most ITEM_CELLS consecutive cells of
//   one segment along its major axis, the CPU's table lists them in
//   segment order, and a thread finds at most 2·ITEM_CELLS pieces, in
//   32 bits for a segment `walk_fits_32()` admits and otherwise with two
//   of its divisions in 64 bits (`walk()`), the count and the emit alike;
// - the scan (`raster_scan_reduce()`, `raster_scan_sums()`,
//   `raster_scan_blocks()`, a reduce-then-scan over blocks of SCAN_BLOCK
//   words) turns the counts into each cell run's first position and
//   writes the total;
// - `raster_emit()` writes each cell run's pieces at its position, in
//   travel order, as PIECE_KEY words, so that each segment's pieces come
//   in travel order and segments in order;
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
// columns, the scan's 8 steps and 4 values per thread, the 32 steps of the
// binary searches in `lower_bound()`, `batch_row_words()` and
// `compact_row()`) or a count an earlier kernel wrote clamped to a bound
// the CPU wrote in the parameters: a scan's length and with it
// `raster_scan_sums()`' chunk count (ScanParams::cap), a run's keys and
// the key, run and entry counts of the reduce (RasterParams::keys_cap, a
// merge key's index below RasterParams::values_cap), an entry's rows
// (RasterParams::rows_cap), and a batch's entries (BatchParams::pieces_cap).
// The clamps also keep in range the indices each clamped loop takes from
// its own counter. The key writes and the key count are clamped to the
// piece bound too: a batch's (BatchParams::pieces_cap: `walk()`'s `cap`,
// `batch_emit()` and `batch_heads()`), since a flat chain's bounds are
// derived rather than walked (design/017), and a fill's or a chunk's
// (RasterParams::keys_cap: `raster_emit()`); `batch_emit()` and
// `raster_emit()` set bit 0 of RC_OVERFLOW when they clamp. Indices taken
// from other words a kernel wrote (the pool's `entry_end`, a fill index
// from `entry_fill` or a key, a scan position) are not clamped: a wrong
// count upstream can make them access past a buffer. On valid data each
// clamp returns the count unchanged.
// The three scan kernels use RASTER_THREADS words (1 KB) of threadgroup
// memory; the others use none.

// The bits of a merge key below its pixel: a partial sum's index.
constant ulong INDEX_MASK = (1ul << PIECE_SORT_LO) - 1ul;

// The structs RasterParams, ScanParams, BatchParams, CompactRow,
// CompactParams, IntoPool and LinkParams come from the declarations
// generated from `spinext_metal::msl::KERNEL_STRUCTS`, after the header;
// their Rust declarations document their fields.

// ------------------------------------------------------------- pieces

// Subpixels per pixel (R2).
constant int SUB = 32;

// Added to a piece's area (R26: |area| ≤ 2047) in the keys' area field:
// `spinext_core::layout::PIECE_AREA_BIAS`, which a test of this crate
// compares with it. The shared header's constant of that name is not it.
constant uint AREA_BIAS = 2047u;

// R7's largest prepared vertex coordinate in magnitude.
constant uint NARROW_COORD = 1u << 20;

// A band piece at most this many times as wide as it is high has the
// closed forms of `cover_column()` and of `walk()`'s count, which need no
// division: 64·e + 1024 for the least e there is, 1.
constant int CLOSED_WIDTH = 1088;

// The largest d with 32·d² < 2^32: up to it R25's h·d² fits an unsigned
// 32-bit integer whatever h is.
constant uint NARROW_SQUARE = 11585u;

// ⌊v / 32⌋ (R3).
static inline int floor_sub(int v) {
    return v >> 5;
}

// ⌊a / b⌋ for b > 0 (R3).
static inline int floor_div(int a, int b) {
    int q = a / b;
    return (a % b != 0 && a < 0) ? q - 1 : q;
}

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

// A segment's cuts on row lines, measured from a cell run's anchor: the
// cut of row line y is base + rhu(n0 + mul·(y − from), den), den > 0.
struct RowCuts {
    int base;
    int n0;
    int mul;
    int from;
    int den;
};

static inline int row_cut(thread const RowCuts& c, int y) {
    return c.base + anchored_rhu(c.n0 + c.mul * (y - c.from), c.den);
}

// The grid lines (multiples of SUB) strictly between `from` and `to`, in
// order from `from`: the first, the step between them, and how many.
struct Lines {
    int first;
    int step;
    uint count;
};

static inline Lines grid_lines(int from, int to) {
    Lines l;
    if (to > from) {
        l.first = SUB * (floor_sub(from) + 1);
        l.step = SUB;
        l.count = to > l.first ? uint(floor_sub(to - l.first + SUB - 1)) : 0u;
    } else {
        l.first = SUB * floor_sub(from - 1);
        l.step = -SUB;
        l.count = l.first > to ? uint(floor_sub(l.first - to + SUB - 1)) : 0u;
    }
    return l;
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
    int row0;
    int column0;
    uint row_shift;
    uint row_bits;
    uint column_shift;
    uint column_bits;
};

// The piece (cover, area) of pixel (px, py) packed as `k` says, each field
// plus its bias. Every field is masked to fewer than 32 bits, so the low
// 32 bits that uint() keeps are all the key takes.
static inline ulong pack_piece(thread const KeyPack& k, int px, int py, int cover, int area) {
    ulong value = ((ulong(uint(cover + int(PIECE_COVER_BIAS))) & PIECE_KEY_COVER_MASK)
                   << PIECE_KEY_COVER_SHIFT) |
                  ((ulong(uint(area + int(AREA_BIAS))) & PIECE_KEY_AREA_MASK)
                   << PIECE_KEY_AREA_SHIFT);
    if (!k.batch) {
        return ((ulong(uint(py + int(PIECE_XY_BIAS))) & PIECE_KEY_PY_MASK) << PIECE_KEY_PY_SHIFT) |
               ((ulong(uint(px + int(PIECE_XY_BIAS))) & PIECE_KEY_PX_MASK) << PIECE_KEY_PX_SHIFT) |
               value;
    }
    return k.fill | batch_put(uint(py - k.row0), k.row_shift, k.row_bits) |
           batch_put(uint(px - k.column0), k.column_shift, k.column_bits) | value;
}

// A PIECE_KEY's field, bias removed.
static inline int piece_field(ulong key, uint shift, ulong mask, uint bias) {
    return int((key >> shift) & mask) - int(bias);
}

// Whether every quantity `walk()` computes for `s` fits a signed 32-bit
// integer: each coordinate at most 2^20 in magnitude,
// |x1 − x0|·|y1 − y0| < 2^31, and every band piece narrower than 2^13,
// which holds when |x1 − x0| is or when the segment crosses at most 255
// columns a row (`walk_fits_32()` in the model states the proof). The
// range test is on uint(v) + 2^20, which wraps for every v outside
// [−2^20, 2^20] to a value above 2^21; the differences are then at most
// 2^21 and their product is taken in 64 bits.
static inline bool walk_fits_32(Segment s) {
    bool in_range = uint(s.x0) + NARROW_COORD <= 2u * NARROW_COORD &&
                    uint(s.y0) + NARROW_COORD <= 2u * NARROW_COORD &&
                    uint(s.x1) + NARROW_COORD <= 2u * NARROW_COORD &&
                    uint(s.y1) + NARROW_COORD <= 2u * NARROW_COORD;
    if (!in_range) {
        return false;
    }
    uint adx = uint(abs(s.x1 - s.x0));
    uint ady = uint(abs(s.y1 - s.y0));
    return ulong(adx) * ulong(ady) < (1ul << 31) && (adx < (1u << 13) || adx <= 255u * ady);
}

// A band piece (R24): h, its left and right ends xl and xr, w = xr − xl.
struct Band {
    int h;
    int xl;
    int xr;
    int w;
};

// R25's K(c). WIDE: h·(c − xl)² may pass 32 bits (it is below 2^47). It
// does so only far from xl, while a segment is WIDE mostly for its length,
// whatever the width of its band pieces: the test on d keeps those of a long
// diagonal, with a division a column, in 32-bit arithmetic.
template <bool WIDE>
static inline int area_left(thread const Band& b, int c) {
    if (c <= b.xl) {
        return 0;
    }
    if (c >= b.xr) {
        return b.h * b.w + 2 * b.h * (c - b.xr);
    }
    uint d = uint(c - b.xl);
    if (WIDE && d > NARROW_SQUARE) {
        return int(ulong(uint(b.h) * d) * ulong(d) / ulong(uint(b.w)));
    }
    return int(uint(b.h) * d * d / uint(b.w));
}

// R26's q, the column of the cover, from the band piece alone, so that
// every cell run it passes through finds the same: p = ⌊xl / 32⌋ where
// T(p) ≠ 0 (T(p) is 0 only where the piece crosses the line at 32·p + 32
// and h·e² < w, e ≤ 32 its distance from xl), otherwise the least i > p
// with 64·(32·i − xl) + 1024 ≥ ⌈w / h⌉. At i = p + 1 the left side is
// 64·e + 1024 ≥ CLOSED_WIDTH, so q is p + 1 up to that slope. The test for
// it is there for time alone: threads run in groups that step together, so
// a division that one thread in dozens needs is waited for by all.
static inline int cover_column(thread const Band& b, int p) {
    int e = SUB * p + SUB - b.xl;
    if (b.w <= e || b.h * e * e >= b.w) {
        return p;
    }
    if (b.w <= CLOSED_WIDTH * b.h) {
        return p + 1;
    }
    int need = (b.w + b.h - 1) / b.h;
    return max(p + 1, (64 * b.xl + need + 1023) >> 11);
}

// R24 to R26: walks the pieces of cell run `item` of segment `s` in travel
// order and returns how many there are. A piece is a band piece's pair
// (cover, area) at one pixel, pairs (0, 0) left out; travel order takes the
// band pieces from (x0, y0) to (x1, y1) and each one's columns from the
// one it is entered in. With `emit`, writes the n-th piece to
// keys[at + n], packed as `k` says, when at + n is below `cap` (the keys
// the buffer holds; design/017, "When a bound is wrong"), and skips the
// write otherwise.
//
// Without `emit` only the number is wanted, and a band piece with
// w ≤ CLOSED_WIDTH·h gives it without R25's division a column: its
// columns, less p where the cover is not in it, less the last column e where
// e > q and h·(xr − 32·e)² < w. For every other pair is not (0, 0):
// - column q's has the cover, ±h;
// - a column before q is p, as q ≤ p + 1, and T(p) = 0 there (R26);
// - after q, with δ = xr − (32·i + 32), 64·h − T(i) is
//   ⌊h·(δ + 32)² / w⌋ − ⌊h·δ² / w⌋ where δ > 0, and those quotients are
//   h·(64·δ + 1024) / w ≥ 1 apart; in the last column it is
//   ⌊h·(δ + 32)² / w⌋.
// With the divisions the count pass would do the emit's arithmetic a second
// time; the flatter band pieces keep them, since pairs of (0, 0) may lie
// anywhere in those. `emit` is a constant at each call, so that each kernel
// is compiled with its own half alone.
//
// A cell run is ITEM_CELLS cells along the major axis (design/008). Where
// that is y a cell is a band piece, and the run holds whole ones. Where it
// is x a cell is a pixel column, and the run holds those of its columns of
// every band piece that enters them: from the band piece the exact segment
// is in at the run's first major line, to the first whose far end reaches
// the column line that ends the run, or the segment's last.
//
// Each step of the loop is one column of one band piece, or the first band
// piece where rounding puts it wholly before the run. That makes at most
// 2·ITEM_CELLS steps (`item_pieces()` in the model: the cuts of a segment
// whose major axis is x are at least 32 apart; a band piece of one whose
// major axis is y is at most 32 wide, so it has at most 2 columns), the
// loop's bound. A band piece counted in closed form takes one step.
//
// Each cut is measured from the run's anchor (U, q, r), through which the
// segment passes at (U, q + r / d) exactly, U a major line (or u0 for cell
// 0): with u the major coordinate, v the other, du = u1 − u0,
// dv = v1 − v0, d = |du| and s the sign of du, q = v0 + ⌊s·dv·(U − u0) / d⌋
// and r the remainder, which equal R24's of the full numerator. The cut of
// row line y is q + rhu(r + s·dv·(y − U), d) where the major axis is y and
// U + rhu(du·(y − q) − s·r, dv) where it is x, each equal to R24's. With
// B = ITEM_CELLS, |2n + d| < (64·B + 3)·d for the first; for the second
// the lines lie up to a row outside the run and |2n + |dv|| ≤ (64·B + 65)·d.
// With d ≤ 2^21 under R7 and (64·B + 65)·2^21 < 2^31 (asserted beside
// `spinext_core::layout::ITEM_CELLS`) every numerator and divisor fits 32
// bits, and every product is below 2^30. `anchored_item_points()` in the
// model proves and checks these bounds.
//
// Two operations need more: the anchor's division, whose numerator is
// below |dx|·|dy|, and R25's, whose is below h·w². WIDE takes the first in
// 64 bits, and the second where it needs them (`area_left()`); without it
// `walk_fits_32()` must admit `s`.
template <bool WIDE>
static inline uint walk(Segment s, BatchItem item, bool emit, device ulong* keys, uint at,
                        thread const KeyPack& k, uint cap) {
    int dx = s.x1 - s.x0;
    int dy = s.y1 - s.y0;
    if (dy == 0) {
        return 0u;
    }
    Lines rows = grid_lines(s.y0, s.y1);
    bool major_y = abs(dy) >= abs(dx);
    int u0 = major_y ? s.y0 : s.x0;
    int v0 = major_y ? s.x0 : s.y0;
    int du = major_y ? dy : dx;
    int dv = major_y ? dx : dy;
    int d = abs(du);
    int s_u = du > 0 ? 1 : -1;
    int s_v = dv < 0 ? -1 : 1;
    // The anchor, and the row lines behind the run's first band piece.
    int u = u0;
    int q = v0;
    int r = 0;
    uint a = 0u;
    if (item.first != 0u) {
        int base = du > 0 ? SUB * (floor_sub(u0) + 1) : SUB * floor_sub(u0 - 1);
        u = base + s_u * SUB * int(item.first - 1u);
        int quotient;
        if (WIDE) {
            long t = long(s_u * dv) * long(u - u0);
            long wide = floor_div(t, long(d));
            quotient = int(wide);
            r = int(t - wide * long(d));
        } else {
            int t = s_u * dv * (u - u0);
            quotient = floor_div(t, d);
            r = t - quotient * d;
        }
        q = v0 + quotient;
        if (major_y) {
            a = item.first;
        } else if (dv > 0) {
            a = uint(floor_sub(q) - floor_sub(v0));
        } else {
            a = uint(floor_sub(v0 + SUB - 1) - floor_sub(q + (r != 0 ? 1 : 0) + SUB - 1));
        }
    }
    RowCuts cuts;
    if (major_y) {
        cuts = RowCuts{q, r, s_u * dv, u, d};
    } else {
        // The sign of dv moved to the numerator.
        cuts = RowCuts{u, -s_v * s_u * r, s_v * du, q, abs(dv)};
    }
    // Columns times `sx` grow in travel order: the run's first and last,
    // and the column line that ends it. No limit where the axis is y.
    int sx = dx < 0 ? -1 : 1;
    int run_first = -2147483647;
    int run_last = 2147483647;
    int end_line = 0;
    if (!major_y) {
        run_first = (sx > 0 ? floor_sub(s.x0) : -floor_sub(s.x0 - 1)) + int(item.first);
        run_last = run_first + int(ITEM_CELLS) - 1;
        end_line = SUB * sx * run_last + (sx > 0 ? SUB : 0);
    }
    uint end = item.first + ITEM_CELLS;
    int sign = dy > 0 ? 1 : -1;
    // The band piece's far end, which is the next one's near end.
    int xb = s.x0;
    int yb = s.y0;
    if (a != 0u) {
        yb = rows.first + int(a - 1u) * rows.step;
        xb = row_cut(cuts, yb);
    }
    Band b = {0, 0, 0, 0};
    int row = 0;
    int cover_at = 0;
    // The columns left of the band piece, times `sx`: `c` to `last`.
    int c = 1;
    int last = 0;
    // K at the column line on the near side of column `c`.
    int near = 0;
    bool stop = false;
    uint n = 0u;
    for (uint step = 0u; step < 2u * ITEM_CELLS; ++step) {
        if (c > last) {
            if (stop) {
                break;
            }
            int xa = xb;
            int ya = yb;
            if (a < rows.count) {
                yb = rows.first + int(a) * rows.step;
                xb = row_cut(cuts, yb);
                a += 1u;
                stop = major_y ? a == end : (sx > 0 ? xb >= end_line : xb <= end_line);
            } else {
                yb = s.y1;
                xb = s.x1;
                stop = true;
            }
            row = floor_sub(min(ya, yb));
            b.h = abs(yb - ya);
            b.xl = min(xa, xb);
            b.xr = max(xa, xb);
            b.w = b.xr - b.xl;
            int p = floor_sub(b.xl);
            // r − 1, or p where r = p: a vertical piece on a column line.
            int e = max(p, floor_sub(b.xr + SUB - 1) - 1);
            cover_at = cover_column(b, p);
            c = max(sx > 0 ? p : -e, run_first);
            last = min(sx > 0 ? e : -p, run_last);
            if (!emit && b.w <= CLOSED_WIDTH * b.h) {
                if (c <= last) {
                    int tail = b.xr - SUB * e;
                    n += uint(last - c + 1);
                    if (cover_at != p && (sx > 0 ? c : -last) == p) {
                        n -= 1u;
                    }
                    if (e > cover_at && (sx > 0 ? last : -c) == e && b.h * tail * tail < b.w) {
                        n -= 1u;
                    }
                    c = last + 1;
                }
                continue;
            }
            near = area_left<WIDE>(b, SUB * sx * c + (sx > 0 ? 0 : SUB));
        }
        if (c <= last) {
            int i = sx * c;
            int far = area_left<WIDE>(b, SUB * i + (sx > 0 ? SUB : 0));
            int t = sx * (far - near);
            int cover = i == cover_at ? sign * b.h : 0;
            int area = i < cover_at ? -sign * t : sign * (2 * SUB * b.h - t);
            if (cover != 0 || area != 0) {
                if (emit && at + n < cap) {
                    keys[at + n] = pack_piece(k, i, row, cover, area);
                }
                n += 1u;
            }
            near = far;
            c += 1;
        }
    }
    return n;
}

// The walk of cell run `item` of `s`: in 32 bits throughout when
// `walk_fits_32()` admits `s`. Count and emit take the same one.
static inline uint walk_any(Segment s, BatchItem item, bool emit, device ulong* keys, uint at,
                            thread const KeyPack& k, uint cap) {
    if (walk_fits_32(s)) {
        return walk<false>(s, item, emit, keys, at, k, cap);
    }
    return walk<true>(s, item, emit, keys, at, k, cap);
}

// The packing of design/006's per-fill pieces.
constant KeyPack PLAIN = {false, 0ul, 0, 0, 0u, 0u, 0u, 0u};

// Count: one thread per cell run writes its number of pieces, and no key
// (the cap is 0).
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
    counts[gid] = walk_any(segments[item.segment], item, false, nullptr, 0u, k, 0u);
}

// Emit: one thread per cell run writes its pieces from its position, each
// key at or past the reduce's key bound `keys_cap` (the keys reserved)
// skipped. Thread 0 clamps the key count RC_KEYS to `keys_cap`, which no
// thread of this dispatch reads, and sets bit 0 of RC_OVERFLOW when it
// clamps, as `batch_emit()` does; on a count within the bound it writes
// nothing.
kernel void raster_emit(device const Segment* segments [[buffer(0)]],
                        device const BatchItem* items [[buffer(1)]],
                        device uint* rc [[buffer(2)]],
                        device const uint* positions [[buffer(3)]],
                        device ulong* keys [[buffer(4)]],
                        constant RasterParams& p [[buffer(5)]],
                        uint gid [[thread_position_in_grid]]) {
    if (gid == 0u && rc[RC_KEYS] > p.keys_cap) {
        rc[RC_KEYS] = p.keys_cap;
        rc[RC_OVERFLOW] |= 1u;
    }
    if (gid >= rc[RC_ITEMS]) {
        return;
    }
    KeyPack k = PLAIN;
    BatchItem item = items[gid];
    walk_any(segments[item.segment], item, true, keys, positions[gid], k, p.keys_cap);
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
            area += piece_field(key, PIECE_KEY_AREA_SHIFT, PIECE_KEY_AREA_MASK, AREA_BIAS);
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
    k.row0 = b.row0;
    k.column0 = b.column0;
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
