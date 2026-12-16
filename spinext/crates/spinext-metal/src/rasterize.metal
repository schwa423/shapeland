// The rasterize kernels (design/006, "Stage 4"). This source follows the
// header that `spinext_metal::msl::header()` generates from
// `spinext_core::layout`; every layout number below comes from it.
//
// A fill's segments become pieces (R24 to R26) and the sorted pieces an
// entry list, a row table and a header:
//
// - raster_count writes each segment's piece count;
// - the scan (raster_scan_reduce, raster_scan_sums, raster_scan_blocks, a
//   reduce-then-scan over blocks of SCAN_BLOCK words) turns the counts
//   into each segment's first position and writes the total;
// - raster_emit writes each segment's pieces at its position, in order of
//   parameter, as PIECE_KEY words;
// - `spinext-sort` sorts them on bits PIECE_SORT_LO to 63;
// - raster_heads flags the first key of each pixel's run, and the scan
//   numbers the runs; raster_run_starts writes where each run starts;
//   raster_run_sums sums each run's cover and area and flags the runs
//   that do not sum to (0, 0), and the scan numbers those; raster_compact
//   writes them as entries (or, for a fill rasterized in chunks, as
//   partial sums with merge keys); raster_rows writes the row table and
//   each row's running cover sum; raster_header writes the header.
//
// A merge key is a sorted key's pixel bits (PIECE_SORT_LO to 63) with the
// index of a partial sum in the bits below; the same reduce kernels read
// its value from that index when RasterParams::from_values is set.
//
// The counts buffer `rc` holds the stage's sizes, each written by one
// dispatch and read by later ones (RC_* below).
//
// No kernel waits on another threadgroup or reads another threadgroup's
// writes of the same dispatch. Every loop's bound is fixed before the loop
// starts: a segment's row and column cuts, a run's keys, an entry's rows
// and the entries after it, the scan's 8 steps and 4 values per thread,
// and raster_scan_sums' chunk count. The three scan kernels use
// RASTER_THREADS words (1 KB) of threadgroup memory; the others use none.

// Threads per threadgroup of every rasterize kernel.
constant uint RASTER_THREADS = 256u;
// Values each scan thread takes.
constant uint SCAN_PER_THREAD = 4u;
// Values per scan block: RASTER_THREADS · SCAN_PER_THREAD.
constant uint SCAN_BLOCK = 1024u;

// Subpixels per pixel (R2).
constant long SUB = 32;

// The bits of a merge key below its pixel: a partial sum's index.
constant ulong INDEX_MASK = (1ul << PIECE_SORT_LO) - 1ul;

// Words of the counts buffer.
// The keys the reduce takes: the pieces, or the merge keys.
constant uint RC_KEYS = 0u;
// The runs of equal pixel among the sorted keys.
constant uint RC_RUNS = 1u;
// The runs that do not sum to (0, 0): entries or partial sums written.
constant uint RC_ENTRIES = 2u;
// The least and greatest column of the entries, as int.
constant uint RC_MIN_I = 3u;
constant uint RC_MAX_I = 4u;
// Nonzero when some row's covers do not sum to zero.
constant uint RC_OPEN = 5u;
// The segments.
constant uint RC_SEGMENTS = 6u;

// The reduce kernels' parameters, words of their parameter buffer.
struct RasterParams {
    // RULE_NON_ZERO or RULE_EVEN_ODD, for the header.
    uint rule;
    // 1: a key is a merge key, its value the partial sum at its index.
    uint from_values;
    // 1: raster_compact writes merge keys and partial sums, else entries.
    uint to_partials;
    // The first slot raster_compact writes when to_partials is 1.
    uint base;
    // The row starts the row table's buffer holds.
    uint rows_cap;
};

// A scan's parameters: which word of the counts buffer holds its length
// and which word it writes its total to.
struct ScanParams {
    uint len_word;
    uint total_word;
};

// ------------------------------------------------------------- pieces

// ⌊a / b⌋ for b > 0 (R3).
static inline long floor_div(long a, long b) {
    long q = a / b;
    return (a % b != 0 && a < 0) ? q - 1 : q;
}

// The integer nearest n / d, ties toward +∞ (R3's rhu), for d ≠ 0.
static inline long rhu(long n, long d) {
    if (d < 0) {
        n = -n;
        d = -d;
    }
    return floor_div(2 * n + d, 2 * d);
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

// A PIECE_KEY's field, bias removed.
static inline int piece_field(ulong key, uint shift, ulong mask, uint bias) {
    return int((key >> shift) & mask) - int(bias);
}

// R24, R25: walks segment `s`'s pieces in order of parameter (a row and a
// column cut at the same parameter counted once) and returns how many
// there are, 0 for a horizontal segment (R23). With `emit`, writes the
// n-th piece to keys[at + n].
static inline uint walk(Segment s, bool emit, device ulong* keys, uint at) {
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
    long xa = x0;
    long ya = y0;
    uint a = 0u;
    uint b = 0u;
    uint n = 0u;
    uint cuts = rows.count + cols.count;
    for (uint step = 0u; step < cuts; ++step) {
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
            long r = abs(yy - y0) * den_c;
            long c = abs(xx - x0) * den_r;
            order = r < c ? -1 : (r > c ? 1 : 0);
        }
        long xb;
        long yb;
        if (order < 0) {
            xb = rhu(x0 * (y1 - yy) + x1 * (yy - y0), dy);
            yb = yy;
            a += 1u;
        } else if (order > 0) {
            xb = xx;
            yb = rhu(y0 * (x1 - xx) + y1 * (xx - x0), dx);
            b += 1u;
        } else {
            // The same lattice point, exact in both coordinates.
            xb = xx;
            yb = yy;
            a += 1u;
            b += 1u;
        }
        if (emit) {
            keys[at + n] = piece_key(xa, ya, xb, yb);
        }
        n += 1u;
        xa = xb;
        ya = yb;
    }
    if (emit) {
        keys[at + n] = piece_key(xa, ya, x1, y1);
    }
    return n + 1u;
}

// Count: one thread per segment writes its number of pieces.
kernel void raster_count(device const Segment* segments [[buffer(0)]],
                         device const uint* rc [[buffer(1)]],
                         device uint* counts [[buffer(2)]],
                         uint gid [[thread_position_in_grid]]) {
    if (gid >= rc[RC_SEGMENTS]) {
        return;
    }
    counts[gid] = walk(segments[gid], false, nullptr, 0u);
}

// Emit: one thread per segment writes its pieces from its position.
kernel void raster_emit(device const Segment* segments [[buffer(0)]],
                        device const uint* rc [[buffer(1)]],
                        device const uint* positions [[buffer(2)]],
                        device ulong* keys [[buffer(3)]],
                        uint gid [[thread_position_in_grid]]) {
    if (gid >= rc[RC_SEGMENTS]) {
        return;
    }
    walk(segments[gid], true, keys, positions[gid]);
}

// ---------------------------------------------------------------- scan

// The exclusive prefix sum of one value per thread across the threadgroup
// (Hillis and Steele, 8 steps over RASTER_THREADS words of `tmp`); sets
// `total` to the sum of every thread's value.
static inline uint group_exclusive(uint v, uint lid, threadgroup uint* tmp, thread uint& total) {
    tmp[lid] = v;
    threadgroup_barrier(mem_flags::mem_threadgroup);
    for (uint off = 1u; off < RASTER_THREADS; off <<= 1u) {
        uint add = lid >= off ? tmp[lid - off] : 0u;
        threadgroup_barrier(mem_flags::mem_threadgroup);
        tmp[lid] += add;
        threadgroup_barrier(mem_flags::mem_threadgroup);
    }
    uint inclusive = tmp[lid];
    total = tmp[RASTER_THREADS - 1u];
    threadgroup_barrier(mem_flags::mem_threadgroup);
    return inclusive - v;
}

// Reduce: one threadgroup per scan block writes the sum of its values to
// `sums`. A block past the length writes nothing.
kernel void raster_scan_reduce(device const uint* values [[buffer(0)]],
                               constant ScanParams& sp [[buffer(1)]],
                               device const uint* rc [[buffer(2)]],
                               device uint* sums [[buffer(3)]],
                               uint group [[threadgroup_position_in_grid]],
                               uint lid [[thread_position_in_threadgroup]]) {
    uint len = rc[sp.len_word];
    if (group * SCAN_BLOCK >= len) {
        return;
    }
    threadgroup uint tmp[RASTER_THREADS];
    uint at = group * SCAN_BLOCK + lid * SCAN_PER_THREAD;
    uint v = 0u;
    for (uint q = 0u; q < SCAN_PER_THREAD; ++q) {
        if (at + q < len) {
            v += values[at + q];
        }
    }
    uint total;
    group_exclusive(v, lid, tmp, total);
    if (lid == 0u) {
        sums[group] = total;
    }
}

// Scan of the reductions: one threadgroup turns the blocks' sums, in
// place, into each block's exclusive start, SCAN_BLOCK sums per chunk, and
// writes the total to word `total_word` of the counts buffer.
kernel void raster_scan_sums(device uint* sums [[buffer(0)]],
                             constant ScanParams& sp [[buffer(1)]],
                             device uint* rc [[buffer(2)]],
                             uint lid [[thread_position_in_threadgroup]]) {
    threadgroup uint tmp[RASTER_THREADS];
    uint blocks = (rc[sp.len_word] + SCAN_BLOCK - 1u) / SCAN_BLOCK;
    uint chunks = (blocks + SCAN_BLOCK - 1u) / SCAN_BLOCK;
    uint carry = 0u;
    for (uint chunk = 0u; chunk < chunks; ++chunk) {
        uint at = chunk * SCAN_BLOCK + lid * SCAN_PER_THREAD;
        uint v[SCAN_PER_THREAD];
        uint sum = 0u;
        for (uint q = 0u; q < SCAN_PER_THREAD; ++q) {
            v[q] = at + q < blocks ? sums[at + q] : 0u;
            sum += v[q];
        }
        uint total;
        uint start = carry + group_exclusive(sum, lid, tmp, total);
        for (uint q = 0u; q < SCAN_PER_THREAD; ++q) {
            if (at + q < blocks) {
                sums[at + q] = start;
            }
            start += v[q];
        }
        carry += total;
    }
    if (lid == 0u) {
        rc[sp.total_word] = carry;
    }
}

// Scan within blocks: one threadgroup per scan block writes each value's
// exclusive position, its block's start plus the values before it in the
// block. A block past the length writes nothing.
kernel void raster_scan_blocks(device const uint* values [[buffer(0)]],
                               constant ScanParams& sp [[buffer(1)]],
                               device const uint* rc [[buffer(2)]],
                               device const uint* starts [[buffer(3)]],
                               device uint* positions [[buffer(4)]],
                               uint group [[threadgroup_position_in_grid]],
                               uint lid [[thread_position_in_threadgroup]]) {
    uint len = rc[sp.len_word];
    if (group * SCAN_BLOCK >= len) {
        return;
    }
    threadgroup uint tmp[RASTER_THREADS];
    uint at = group * SCAN_BLOCK + lid * SCAN_PER_THREAD;
    uint v[SCAN_PER_THREAD];
    uint sum = 0u;
    for (uint q = 0u; q < SCAN_PER_THREAD; ++q) {
        v[q] = at + q < len ? values[at + q] : 0u;
        sum += v[q];
    }
    uint total;
    uint start = starts[group] + group_exclusive(sum, lid, tmp, total);
    for (uint q = 0u; q < SCAN_PER_THREAD; ++q) {
        if (at + q < len) {
            positions[at + q] = start;
        }
        start += v[q];
    }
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
// writes 1 to `keep` unless the sum is (0, 0).
kernel void raster_run_sums(device const ulong* keys [[buffer(0)]],
                            device const uint* run_start [[buffer(1)]],
                            device const uint* rc [[buffer(2)]],
                            constant RasterParams& p [[buffer(3)]],
                            device const int2* values [[buffer(4)]],
                            device int2* run_sums [[buffer(5)]],
                            device uint* keep [[buffer(6)]],
                            uint gid [[thread_position_in_grid]]) {
    uint runs = rc[RC_RUNS];
    if (gid >= runs) {
        return;
    }
    uint start = run_start[gid];
    uint end = gid + 1u < runs ? run_start[gid + 1u] : rc[RC_KEYS];
    int cover = 0;
    int area = 0;
    for (uint e = start; e < end; ++e) {
        ulong key = keys[e];
        if (p.from_values != 0u) {
            int2 v = values[uint(key & INDEX_MASK)];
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
// runs: as an entry (prefix 0 until raster_rows) with its row, folding its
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
        uint slot = p.base + at;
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
// covers do not sum to zero.
kernel void raster_rows(device const int* entry_rows [[buffer(0)]],
                        device atomic_uint* rc [[buffer(1)]],
                        constant RasterParams& p [[buffer(2)]],
                        device Entry* entries [[buffer(3)]],
                        device uint* row_starts [[buffer(4)]],
                        uint gid [[thread_position_in_grid]]) {
    uint n = atomic_load_explicit(&rc[RC_ENTRIES], memory_order_relaxed);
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
    uint count = uint(row - above);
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
