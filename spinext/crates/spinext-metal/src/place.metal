// The place kernels (design/006, "Stage 3: place"). This source follows
// the header that `spinext_metal::msl::header()` generates from
// `spinext_core::layout`; every layout number below comes from it.
//
// One thread takes one (item, tile) candidate. Five dispatches give every
// key a position fixed by the frame alone:
//
// - place_count writes 1 for a candidate with a key, else 0;
// - place_reduce, place_scan_sums and place_scan_blocks turn those flags
//   into exclusive positions (a reduce-then-scan over blocks of
//   SCAN_BLOCK flags) and write the total to the counts buffer;
// - place_write recomputes each candidate with a key, adds it to its tile
//   row's count, and writes its key and record at its position when the
//   position is below the capacity.
//
// Keys are packed at shifts the parameters give (design/007, "Keys packed
// into the bits a frame uses"): the tile counted from a key origin, the
// instance index, the slot when the pass has one, and the record index in
// the KEY_RECORD bits. The CPU sizes the capacity to the candidates, so a
// render's pass never drops a key.
//
// place_given then writes min(total, capacity) into the segment and
// composite kernels' parameters, the keys they may read.
//
// No kernel waits on another threadgroup or reads another threadgroup's
// writes of the same dispatch. Every loop's bound is fixed before the loop
// starts: T, a binary search's 33 halvings, the scan's 8 steps and 4
// values per thread, and place_scan_sums' chunk count. place_count and
// place_write use no threadgroup memory; the three scan kernels use
// PLACE_THREADS words (1 KB).

// Threads per threadgroup of every place kernel.
constant uint PLACE_THREADS = 256u;
// Flags each scan thread takes.
constant uint SCAN_PER_THREAD = 4u;
// Flags per scan block: PLACE_THREADS · SCAN_PER_THREAD.
constant uint SCAN_BLOCK = 1024u;

// The place kernels' parameters, words of their parameter buffer.
struct PlaceParams {
    // The candidates: the last item's prefix plus its tile count.
    uint candidates;
    // The place items.
    uint items;
    // The most keys and records written.
    uint capacity;
    // The tile size T.
    uint tile;
    // D_T's box: its top-left tile and its width in tiles.
    uint tx0;
    uint ty0;
    uint box_width;
    // Scan blocks: ceil(candidates / SCAN_BLOCK).
    uint blocks;
    // The key's fields' shifts, each at most 63; a field of width 0 holds
    // 0 there.
    uint ty_shift;
    uint tx_shift;
    uint k_shift;
    uint slot_shift;
    // 1 when the key has a slot bit, else 0 (no clip keys).
    uint slot_bits;
    // The tile the key's tile fields count from.
    uint key_tx0;
    uint key_ty0;
    uint reserved0;
};

// The item of candidate `c`: the last of `n` items whose prefix is at most
// `c`. Item 0's prefix is 0, so there is one. At most 33 halvings.
static inline uint item_of(device const PlaceItem* items, uint n, uint c) {
    uint lo = 0u;
    uint hi = n;
    for (uint step = 0u; step < 33u && lo < hi; ++step) {
        uint mid = lo + (hi - lo) / 2u;
        if (items[mid].prefix <= c) {
            lo = mid + 1u;
        } else {
            hi = mid;
        }
    }
    return lo - 1u;
}

// The first of the `len` entries from `base` whose column is at or right
// of `col`, counted from `base`. At most 33 halvings.
static inline uint first_at_or_right(device const Entry* entries, uint base, uint len, long col) {
    uint lo = 0u;
    uint hi = len;
    for (uint step = 0u; step < 33u && lo < hi; ++step) {
        uint mid = lo + (hi - lo) / 2u;
        if (long(entries[base + mid].i) < col) {
            lo = mid + 1u;
        } else {
            hi = mid;
        }
    }
    return lo;
}

// Whether the item's raster has a key in surface tile (tx, ty), a damaged
// tile of the item's rectangle: some row of the tile has an entry in it or
// a nonzero carry. With `write`, writes the record at `record`: the head
// (`who` with the edge bit) and, for each of the T rows, the pool index
// of the first entry at or right of the tile's left column moved back by
// the offset, the entries inside the tile and the carry, or (0, 0, 0) for
// a row outside the raster.
static inline bool place_candidate(PlaceItem item,
                                   uint tx,
                                   uint ty,
                                   device const InstanceRow* instances,
                                   device const GroupRow* groups,
                                   device const RasterHeader* headers,
                                   device const Entry* entries,
                                   device const uint* row_starts,
                                   uint t,
                                   bool write,
                                   device uint* record) {
    uint who = item.who;
    uint index = (who >> WHO_INDEX_SHIFT) & WHO_INDEX_MASK;
    long dx;
    long dy;
    if (((who >> WHO_CLIP_SHIFT) & WHO_CLIP_MASK) == 1u) {
        dx = long(groups[index].clip_dx);
        dy = long(groups[index].clip_dy);
    } else {
        dx = long(instances[index].dx);
        dy = long(instances[index].dy);
    }
    RasterHeader h = headers[item.header];
    long c0 = long(tx) * long(t) - dx;
    long c1 = c0 + long(t);
    bool edge = false;
    bool any = false;
    for (uint r = 0u; r < t; ++r) {
        long rr = long(ty) * long(t) + long(r) - dy - long(h.j0);
        uint first = 0u;
        uint n = 0u;
        int carry = 0;
        if (rr >= 0 && rr < long(h.rows)) {
            uint at = h.row_base + uint(rr);
            uint s = row_starts[at];
            uint len = row_starts[at + 1u] - s;
            uint base = h.entry_base + s;
            uint a = first_at_or_right(entries, base, len, c0);
            uint b = first_at_or_right(entries, base, len, c1);
            if (a > 0u) {
                carry = entries[base + a - 1u].prefix;
            }
            first = base + a;
            n = b - a;
            edge = edge || n > 0u;
            any = any || n > 0u || carry != 0;
        }
        if (write) {
            uint w = RECORD_HEAD_WORDS + RECORD_ROW_WORDS * r;
            record[w] = first;
            record[w + 1u] = n;
            record[w + 2u] = as_type<uint>(carry);
        }
    }
    if (write) {
        record[0] = who | (edge ? (1u << WHO_EDGE_SHIFT) : 0u);
    }
    return any;
}

// Whether surface tile (tx, ty), in D_T's box, is damaged.
static inline bool damaged(device const uint* bitmask, constant PlaceParams& p, uint tx, uint ty) {
    uint n = (ty - p.ty0) * p.box_width + (tx - p.tx0);
    return ((bitmask[n / 32u] >> (n % 32u)) & 1u) == 1u;
}

// Count: one thread per candidate writes 1 to `flags` if it has a key,
// else 0. Candidates are numbered by the items' prefix, tiles row-major
// within an item.
kernel void place_count(device const PlaceItem* items [[buffer(0)]],
                        device const InstanceRow* instances [[buffer(1)]],
                        device const GroupRow* groups [[buffer(2)]],
                        device const RasterHeader* headers [[buffer(3)]],
                        device const Entry* entries [[buffer(4)]],
                        device const uint* row_starts [[buffer(5)]],
                        device const uint* bitmask [[buffer(6)]],
                        constant PlaceParams& p [[buffer(7)]],
                        device uint* flags [[buffer(8)]],
                        uint gid [[thread_position_in_grid]]) {
    if (gid >= p.candidates) {
        return;
    }
    PlaceItem item = items[item_of(items, p.items, gid)];
    uint c = gid - item.prefix;
    uint width = item.tx1 - item.tx0;
    uint tx = item.tx0 + c % width;
    uint ty = item.ty0 + c / width;
    bool key = damaged(bitmask, p, tx, ty) &&
               place_candidate(item, tx, ty, instances, groups, headers, entries, row_starts,
                               p.tile, false, nullptr);
    flags[gid] = key ? 1u : 0u;
}

// The exclusive prefix sum of one value per thread across the threadgroup
// (Hillis and Steele, 8 steps over PLACE_THREADS words of `tmp`); sets
// `total` to the sum of every thread's value.
static inline uint group_exclusive(uint v, uint lid, threadgroup uint* tmp, thread uint& total) {
    tmp[lid] = v;
    threadgroup_barrier(mem_flags::mem_threadgroup);
    for (uint off = 1u; off < PLACE_THREADS; off <<= 1u) {
        uint add = lid >= off ? tmp[lid - off] : 0u;
        threadgroup_barrier(mem_flags::mem_threadgroup);
        tmp[lid] += add;
        threadgroup_barrier(mem_flags::mem_threadgroup);
    }
    uint inclusive = tmp[lid];
    total = tmp[PLACE_THREADS - 1u];
    threadgroup_barrier(mem_flags::mem_threadgroup);
    return inclusive - v;
}

// Reduce: one threadgroup per scan block writes the sum of its flags to
// `sums`.
kernel void place_reduce(device const uint* flags [[buffer(0)]],
                         constant PlaceParams& p [[buffer(1)]],
                         device uint* sums [[buffer(2)]],
                         uint group [[threadgroup_position_in_grid]],
                         uint lid [[thread_position_in_threadgroup]]) {
    threadgroup uint tmp[PLACE_THREADS];
    uint at = group * SCAN_BLOCK + lid * SCAN_PER_THREAD;
    uint v = 0u;
    for (uint q = 0u; q < SCAN_PER_THREAD; ++q) {
        if (at + q < p.candidates) {
            v += flags[at + q];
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
// writes the total to the counts buffer.
kernel void place_scan_sums(device uint* sums [[buffer(0)]],
                            constant PlaceParams& p [[buffer(1)]],
                            device uint* counts [[buffer(2)]],
                            uint lid [[thread_position_in_threadgroup]]) {
    threadgroup uint tmp[PLACE_THREADS];
    uint chunks = (p.blocks + SCAN_BLOCK - 1u) / SCAN_BLOCK;
    uint carry = 0u;
    for (uint chunk = 0u; chunk < chunks; ++chunk) {
        uint at = chunk * SCAN_BLOCK + lid * SCAN_PER_THREAD;
        uint v[SCAN_PER_THREAD];
        uint sum = 0u;
        for (uint q = 0u; q < SCAN_PER_THREAD; ++q) {
            v[q] = at + q < p.blocks ? sums[at + q] : 0u;
            sum += v[q];
        }
        uint total;
        uint start = carry + group_exclusive(sum, lid, tmp, total);
        for (uint q = 0u; q < SCAN_PER_THREAD; ++q) {
            if (at + q < p.blocks) {
                sums[at + q] = start;
            }
            start += v[q];
        }
        carry += total;
    }
    if (lid == 0u) {
        counts[COUNT_TOTAL] = carry;
    }
}

// Scan within blocks: one threadgroup per scan block writes each flag's
// exclusive position, its block's start plus the flags before it in the
// block.
kernel void place_scan_blocks(device const uint* flags [[buffer(0)]],
                              constant PlaceParams& p [[buffer(1)]],
                              device const uint* starts [[buffer(2)]],
                              device uint* positions [[buffer(3)]],
                              uint group [[threadgroup_position_in_grid]],
                              uint lid [[thread_position_in_threadgroup]]) {
    threadgroup uint tmp[PLACE_THREADS];
    uint at = group * SCAN_BLOCK + lid * SCAN_PER_THREAD;
    uint v[SCAN_PER_THREAD];
    uint sum = 0u;
    for (uint q = 0u; q < SCAN_PER_THREAD; ++q) {
        v[q] = at + q < p.candidates ? flags[at + q] : 0u;
        sum += v[q];
    }
    uint total;
    uint start = starts[group] + group_exclusive(sum, lid, tmp, total);
    for (uint q = 0u; q < SCAN_PER_THREAD; ++q) {
        if (at + q < p.candidates) {
            positions[at + q] = start;
        }
        start += v[q];
    }
}

// Write: one thread per candidate with a key adds it to its tile row's
// count and, when its position is below the capacity, writes its key and
// its record there; the record index is the position.
kernel void place_write(device const PlaceItem* items [[buffer(0)]],
                        device const InstanceRow* instances [[buffer(1)]],
                        device const GroupRow* groups [[buffer(2)]],
                        device const RasterHeader* headers [[buffer(3)]],
                        device const Entry* entries [[buffer(4)]],
                        device const uint* row_starts [[buffer(5)]],
                        device const uint* bitmask [[buffer(6)]],
                        constant PlaceParams& p [[buffer(7)]],
                        device const uint* flags [[buffer(8)]],
                        device const uint* positions [[buffer(9)]],
                        device atomic_uint* counts [[buffer(10)]],
                        device ulong* keys [[buffer(11)]],
                        device uint* records [[buffer(12)]],
                        uint gid [[thread_position_in_grid]]) {
    if (gid >= p.candidates || flags[gid] == 0u) {
        return;
    }
    PlaceItem item = items[item_of(items, p.items, gid)];
    uint c = gid - item.prefix;
    uint width = item.tx1 - item.tx0;
    uint tx = item.tx0 + c % width;
    uint ty = item.ty0 + c / width;
    atomic_fetch_add_explicit(&counts[COUNT_ROWS + (ty - p.ty0)], 1u, memory_order_relaxed);
    uint pos = positions[gid];
    if (pos >= p.capacity) {
        return;
    }
    uint words = RECORD_HEAD_WORDS + RECORD_ROW_WORDS * p.tile;
    place_candidate(item, tx, ty, instances, groups, headers, entries, row_starts, p.tile, true,
                    records + pos * words);
    bool clip = ((item.who >> WHO_CLIP_SHIFT) & WHO_CLIP_MASK) == 1u;
    ulong slot = clip ? ulong(SLOT_CLIP) : ulong(SLOT_INSTANCE);
    ulong key = (ulong(ty - p.key_ty0) << p.ty_shift) | (ulong(tx - p.key_tx0) << p.tx_shift) |
                (ulong(item.k) << p.k_shift) | (ulong(pos) << KEY_RECORD_SHIFT);
    if (p.slot_bits != 0u) {
        key |= slot << p.slot_shift;
    }
    keys[pos] = key;
}

// The keys the segment and composite kernels may read, min(total,
// capacity), written by one thread into word `given[1]` of the segment
// parameters and word `given[2]` of the composite parameters; `given[0]`
// is the capacity.
kernel void place_given(device const uint* counts [[buffer(0)]],
                        constant uint* given [[buffer(1)]],
                        device uint* segment_params [[buffer(2)]],
                        device uint* composite_params [[buffer(3)]],
                        uint gid [[thread_position_in_grid]]) {
    if (gid != 0u) {
        return;
    }
    uint n = min(counts[COUNT_TOTAL], given[0]);
    segment_params[given[1]] = n;
    composite_params[given[2]] = n;
}
