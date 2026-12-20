// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The flat stage (design/017, "The per-frame work"): a flush's flat fills'
// segments, fill indices and item counts made from the arena's stored
// points, and each flat chain's items from its scanned counts. This source
// follows the generated header, the batch structs and
// `spinext_metal::msl::flat_declarations()` (FlatRow, the parameters, k)
// and `flat_constants()` (the counts words); `spinext_metal::model::flat`
// states, word for word, what these kernels write on any input, every
// clamp included.
//
// - `flat_transform()`: one thread per dense segment g of the flush. Its
//   row is the last whose dense base is at most g; its local index
//   l = g - dense base; its subpath the first whose end exceeds l; its
//   successor l + 1, or the subpath's first point at its end. Both points
//   by R19b's vertex rule with k = FLAT_K: S = (A0·q_x + A1·q_y) + C,
//   X = (S + 2^(k-1)) >> k, in `long`. It writes, at out_base + l, the
//   segment, the row's fill index and the item count, 0 for a horizontal
//   segment, else ⌈(M + 1) / ITEM_CELLS⌉ with M the major lines.
// - `flat_expand()`: one thread per item slot of a chain, up to its item
//   bound I: the last segment j whose scanned position is at most the
//   slot, written as the item (j, (slot - position)·ITEM_CELLS); thread 0
//   writes min(total, I) to RC_ITEMS and sets bit 1 of RC_OVERFLOW when
//   the total exceeds I.
//
// Bounds (the kernels' rule, `rasterize.metal`'s header; D-21). Every loop
// is a binary search of at most FLAT_SEARCH_STEPS steps over a range whose
// length the CPU wrote (the rows, a row's subpaths, the chain's segments).
// Every index is clamped, or tested with the thread returning, against a
// count the CPU wrote before the read or write: the thread index against
// the dispatch's count (FlatTransformParams::segments, and for
// `flat_expand()` the scan's total clamped to FlatExpandParams::items);
// the row to rows - 1; l to n - 1; every arena index to arena_words - 1;
// the subpath to subpaths - 1; the output index to slots - 1; the segment
// j to segments - 1 (each count taken as at least 1 before the minus 1).
// The row and segment clamps are the identity while the searches are
// correct, kept as second guards so that no index rests on an argument
// about a search. A thread writes only its own output slot, and thread 0
// of `flat_expand()` two words of its chain's counts row. No threadgroup
// memory, no barrier, no atomic.

// The most steps of a binary search.
constant uint FLAT_SEARCH_STEPS = 32u;

// Subpixels per pixel (R2).
constant long FLAT_SUB = 32;

// ⌊a / b⌋ for b > 0 (R3).
static inline long flat_floor_div(long a, long b) {
    long q = a / b;
    return (a % b != 0 && a < 0) ? q - 1 : q;
}

// The grid lines (multiples of FLAT_SUB) strictly between `from` and `to`,
// as `rasterize.metal`'s `grid_lines()` counts them.
static inline uint flat_lines(long from, long to) {
    if (to > from) {
        long first = FLAT_SUB * (flat_floor_div(from, FLAT_SUB) + 1);
        return to > first ? uint((to - first + FLAT_SUB - 1) / FLAT_SUB) : 0u;
    }
    long first = FLAT_SUB * flat_floor_div(from - 1, FLAT_SUB);
    return first > to ? uint((first - to + FLAT_SUB - 1) / FLAT_SUB) : 0u;
}

// A segment's items: 0 when horizontal, else ⌈(M + 1) / ITEM_CELLS⌉ with M
// the grid lines crossed on its major axis (y when |dy| ≥ |dx|).
static inline uint flat_items(Segment s) {
    if (s.y0 == s.y1) {
        return 0u;
    }
    long dx = abs(long(s.x1) - long(s.x0));
    long dy = abs(long(s.y1) - long(s.y0));
    uint m = dy >= dx ? flat_lines(long(s.y0), long(s.y1)) : flat_lines(long(s.x0), long(s.x1));
    return (m + 1u + ITEM_CELLS - 1u) / ITEM_CELLS;
}

// One coordinate of R19b's vertex rule: (S + 2^(k-1)) >> k, an arithmetic
// shift, with S = (a0·qx + a1·qy) + c. G6 keeps every intermediate below
// 2^63 for a placement the CPU accepted.
static inline int flat_vertex(long a0, long a1, long c, long qx, long qy) {
    long s = (a0 * qx + a1 * qy) + c;
    return int((s + (long(1) << (FLAT_K - 1u))) >> FLAT_K);
}

// Transform: one thread per dense segment of the flush.
kernel void flat_transform(device const FlatRow* rows [[buffer(0)]],
                           device const uint* arena [[buffer(1)]],
                           constant FlatTransformParams& p [[buffer(2)]],
                           device Segment* segments [[buffer(3)]],
                           device uint* fill_index [[buffer(4)]],
                           device uint* item_count [[buffer(5)]],
                           uint g [[thread_position_in_grid]]) {
    if (g >= p.segments) {
        return;
    }
    // The row: the last whose dense base is at most g.
    uint lo = 0u;
    uint hi = p.rows;
    for (uint step = 0u; step < FLAT_SEARCH_STEPS && hi - lo > 1u; ++step) {
        uint mid = lo + (hi - lo) / 2u;
        if (rows[mid].dense_base <= g) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    FlatRow row = rows[min(lo, max(p.rows, 1u) - 1u)];
    uint last_word = max(p.arena_words, 1u) - 1u;
    uint l = min(g - row.dense_base, max(row.segments, 1u) - 1u);
    // The subpath: the first whose end exceeds l.
    uint slo = 0u;
    uint shi = row.subpaths;
    for (uint step = 0u; step < FLAT_SEARCH_STEPS && slo < shi; ++step) {
        uint mid = slo + (shi - slo) / 2u;
        if (arena[min(row.ends_base + mid, last_word)] > l) {
            shi = mid;
        } else {
            slo = mid + 1u;
        }
    }
    uint sub = min(slo, max(row.subpaths, 1u) - 1u);
    uint start = sub == 0u ? 0u : arena[min(row.ends_base + (sub - 1u), last_word)];
    uint end = arena[min(row.ends_base + sub, last_word)];
    uint next = l + 1u == end ? start + 1u : l + 1u;
    uint at0 = row.arena_base + 2u * l;
    uint at1 = row.arena_base + 2u * next;
    long qx0 = long(as_type<int>(arena[min(at0, last_word)]));
    long qy0 = long(as_type<int>(arena[min(at0 + 1u, last_word)]));
    long qx1 = long(as_type<int>(arena[min(at1, last_word)]));
    long qy1 = long(as_type<int>(arena[min(at1 + 1u, last_word)]));
    Segment s;
    s.x0 = flat_vertex(row.a[0], row.a[1], row.c[0], qx0, qy0);
    s.y0 = flat_vertex(row.a[2], row.a[3], row.c[1], qx0, qy0);
    s.x1 = flat_vertex(row.a[0], row.a[1], row.c[0], qx1, qy1);
    s.y1 = flat_vertex(row.a[2], row.a[3], row.c[1], qx1, qy1);
    uint out = min(row.out_base + l, max(p.slots, 1u) - 1u);
    segments[out] = s;
    fill_index[out] = row.fill;
    item_count[out] = flat_items(s);
}

// Expand: one thread per item slot of a chain, its buffers bound at the
// chain's offsets: `positions` the scan of its item counts, `rc` its
// counts row, `items` from its item base.
kernel void flat_expand(device const uint* positions [[buffer(0)]],
                        constant FlatExpandParams& p [[buffer(1)]],
                        device uint* rc [[buffer(2)]],
                        device BatchItem* items [[buffer(3)]],
                        uint gid [[thread_position_in_grid]]) {
    uint total = rc[RC_FLAT_TOTAL];
    uint n = min(total, p.items);
    if (gid == 0u) {
        rc[RC_ITEMS] = n;
        if (total > p.items) {
            rc[RC_OVERFLOW] |= 2u;
        }
    }
    if (gid >= n) {
        return;
    }
    // The segment: the last whose position is at most gid.
    uint lo = 0u;
    uint hi = p.segments;
    for (uint step = 0u; step < FLAT_SEARCH_STEPS && hi - lo > 1u; ++step) {
        uint mid = lo + (hi - lo) / 2u;
        if (positions[mid] <= gid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    uint j = min(lo, max(p.segments, 1u) - 1u);
    BatchItem item;
    item.segment = j;
    item.first = (gid - positions[j]) * ITEM_CELLS;
    items[gid] = item;
}
