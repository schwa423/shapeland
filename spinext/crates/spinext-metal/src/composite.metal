// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The segment and composite kernels (design/006, "Stage 1"). This source
// follows the header that `spinext_metal::msl::header()` generates from
// `spinext_core::layout`; every layout number below comes from it.
//
// Neither kernel uses threadgroup memory, waits on another threadgroup or
// reads another threadgroup's writes. Every loop's bound is fixed before
// the loop starts.

// ------------------------------------------------------------- segment

// The parameter structs SegmentParams and CompositeParams come from the
// declarations generated from `spinext_metal::msl::KERNEL_STRUCTS`, after
// the header; their Rust declarations document their fields.

// A key's instance index.
static inline uint key_instance(ulong key, constant SegmentParams& p) {
    ulong mask = p.instance_bits >= 32u ? 0xfffffffful : ((1ul << p.instance_bits) - 1ul);
    return uint((key >> p.k_shift) & mask);
}

// The bits of a key from `lo` up, which name its tile.
static inline ulong key_tile(ulong key, uint lo) {
    return lo >= 64u ? 0ul : key >> lo;
}

// The first of `n` sorted keys whose tile is at or after `tile`. At most
// 33 halvings: n is below 2^32.
static inline uint lower_bound(device const ulong* keys, uint n, ulong tile, uint lo_bit) {
    uint lo = 0;
    uint hi = n;
    for (uint step = 0; step < 33u && lo < hi; ++step) {
        uint mid = lo + (hi - lo) / 2u;
        if (key_tile(keys[mid], lo_bit) < tile) {
            lo = mid + 1u;
        } else {
            hi = mid;
        }
    }
    return lo;
}

// One thread per tile of D_T's box, row-major: the run of sorted keys with
// that tile, found by two binary searches, or (0, 0) for a tile with no
// keys and for every tile when the count buffer's total exceeds the keys
// given (an overflowed pass).
//
// With the skip on, the run's start then moves up to its last key whose
// record carries the solid mark, and back from there over the keys whose
// instance index is at least the mark's k0 (the clip keys and instances
// of the solid key's chain that composite still needs; keys sort by
// instance index within a tile). Both walks are bounded by the keys
// given. The keys skipped are added to the stats word when there is one.
kernel void segment(device const ulong* keys [[buffer(0)]],
                    device atomic_uint* counts [[buffer(1)]],
                    constant SegmentParams& p [[buffer(2)]],
                    device TileRange* ranges [[buffer(3)]],
                    device const uint* records [[buffer(4)]],
                    uint gid [[thread_position_in_grid]]) {
    uint tiles = p.width * p.height;
    if (gid >= tiles) {
        return;
    }
    TileRange range;
    range.start = 0u;
    range.end = 0u;
    uint skipped = 0u;
    if (atomic_load_explicit(&counts[COUNT_TOTAL], memory_order_relaxed) <= p.keys) {
        ulong tx = ulong(p.tx0 + gid % p.width - p.origin_tx);
        ulong ty = ulong(p.ty0 + gid / p.width - p.origin_ty);
        ulong tile = (ty << p.column_bits) | tx;
        uint start = lower_bound(keys, p.keys, tile, p.tile_lo);
        uint end = lower_bound(keys, p.keys, tile + 1ul, p.tile_lo);
        if (start < end && p.skip != 0u) {
            uint words = RECORD_HEAD_WORDS + RECORD_ROW_WORDS * p.tile;
            uint at = end;
            uint mark = 0u;
            for (uint step = 0u; step < p.keys && at > start; ++step) {
                at -= 1u;
                uint rec = uint((keys[at] >> KEY_RECORD_SHIFT) & KEY_RECORD_MASK) * words;
                uint first = records[rec + RECORD_HEAD_WORDS];
                if ((first & RECORD_SOLID) != 0u) {
                    mark = first;
                    break;
                }
            }
            if (mark != 0u) {
                uint k0 = mark & RECORD_SOLID_START;
                for (uint step = 0u; step < p.keys && at > start; ++step) {
                    if (key_instance(keys[at - 1u], p) < k0) {
                        break;
                    }
                    at -= 1u;
                }
                skipped = at - start;
                start = at;
            }
        }
        if (start < end) {
            range.start = start;
            range.end = end;
        }
    }
    ranges[gid] = range;
    if (p.skip != 0u && p.stats != NO_STATS) {
        uint sum = simd_sum(skipped);
        if (simd_is_first() && sum > 0u) {
            atomic_fetch_add_explicit(&counts[p.stats + 1u], sum, memory_order_relaxed);
        }
    }
}

// ----------------------------------------------------------- composite

// R4: the integer nearest v / 255, for v ≤ 65025, per channel.
static inline uint4 div255(uint4 v) {
    return (v + 128u + ((v + 128u) >> 8)) >> 8;
}

static inline uint div255(uint v) {
    return (v + 128u + ((v + 128u) >> 8)) >> 8;
}

// R32, R33: the coverage, under fill rule `rule`, of the accumulated value
// V = 64·p − a (p a row's carry or an entry's prefix, a the entry's area or
// 0), with every quantity 32 bits wide, as the model's `coverage_32`.
// V itself may exceed 32 bits and is never formed. With ρ = a mod 64 and
// q = p − ⌊a / 64⌋, V = 64·q − ρ. EvenOdd needs only V mod 4096, which is
// (64·(q mod 64) − ρ) mod 4096. NonZero saturates at |V| ≥ 2048, which
// holds whenever q ≥ 33 or q ≤ −32, so q is clamped to [−32, 33] first; q
// is formed in wrapping (uint) arithmetic, and a wrap, possible only for
// |p| near 2^31 as |⌊a / 64⌋| ≤ 2^25, lands at least 2^31 − 2^25 from 0,
// where the clamp saturates on the side that gives the same coverage.
static inline uint coverage(int p, int a, uint rule) {
    // ⌊a / 64⌋: an arithmetic shift; ρ in [0, 64).
    int fa = a >> 6;
    uint rho = uint(a) & 63u;
    uint q = uint(p) - uint(fa);
    uint v;
    if (rule == RULE_EVEN_ODD) {
        v = ((q & 63u) * 64u - rho) & 4095u;
        if (v > 2048u) {
            v = 4096u - v;
        }
    } else {
        int s = clamp(int(q), -32, 33) * 64 - int(rho);
        v = min(uint(abs(s)), 2048u);
    }
    return (255u * v + 1024u) / 2048u;
}

// The element type of a stack level, with the operations R38 to R40
// apply to it. With no macro defined it is the exact mode: four
// premultiplied bytes r, g, b, a, as SPEC requires. SPINEXT_LEVEL_INT16
// and SPINEXT_LEVEL_FLOAT16 select two variants for timing only
// (design/006, "What S4's report must show" item 9; OQ-28): no test runs
// them and their pixels need not equal SPEC's. Each changes only this
// type and these five functions, not the kernel. Coverage `cov`, opacity
// `o` and a group's factor `f` enter every mode as 8-bit integers 0..255,
// as the exact mode reads them.
#if defined(SPINEXT_LEVEL_INT16)

// 16-bit integer levels (OQ-28 candidate B): each channel holds
// v16 = 257·v8 for an 8-bit value v8, so 0..65535 spans 0..255.
// - Widening: a colour byte c becomes c·257 (exact); the background too.
// - R38: s16 = round(cov·o·65535 / 65025), formed as (cov·o·257 + 127) /
//   255 in integers; src = round(c16·s16 / 65535) per channel.
// - R39: out = src + round(dst·(65535 − src_a) / 65535).
// - R40 step 4: t' = round(t·(257·f) / 65535).
// - Every round(v / 65535) is div65535 below, the integer nearest v /
//   65535 for 0 ≤ v ≤ 65535²; no ties arise.
// - Store: the 8-bit value is round(v16 / 257) = (v16 + 128) / 257, once
//   per pixel; no ties arise.
// A level is 8 bytes; the stack of MAX_LEVELS levels is 264 bytes per
// thread (the exact mode's is 132).
typedef ushort4 level_t;

static inline uint4 div65535(uint4 v) {
    uint4 a = v + 32768u;
    return (a + (a >> 16)) >> 16;
}

static inline level_t level_from_rgba8(uint word) {
    return level_t(uint4(as_type<uchar4>(word)) * 257u);
}

static inline level_t level_source(uint cov, uint o, uint color) {
    uint s = (cov * o * 257u + 127u) / 255u;
    return level_t(div65535(uint4(level_from_rgba8(color)) * s));
}

static inline level_t level_over(level_t src, level_t dst) {
    uint inv = 65535u - uint(src.a);
    return level_t(uint4(src) + div65535(uint4(dst) * inv));
}

static inline level_t level_scale(level_t t, uint f) {
    return level_t(div65535(uint4(t) * (f * 257u)));
}

static inline uint level_to_rgba8(level_t l) {
    return as_type<uint>(uchar4((uint4(l) + 128u) / 257u));
}

#elif defined(SPINEXT_LEVEL_FLOAT16)

// float16 levels: each channel holds a `half` in [0, 1], 1 standing for
// 255. Conversions to half round to nearest even (MSL's default).
// - Widening: src = half(c·(cov·o / 16581375)) per channel c, 16581375
//   being 255·65025: computed in float and rounded to half once; the
//   background is half(c / 255).
// - R39: out = src + dst·(1 − src_a), in half arithmetic, each operation
//   rounded to half (the compiler may fuse the multiply and add).
// - R40 step 4: t' = t·half(f / 255), in half arithmetic.
// - Store: the 8-bit value is rint(clamp(float(v), 0, 1)·255), round to
//   nearest even, once per pixel.
// A level is 8 bytes; the stack of MAX_LEVELS levels is 264 bytes per
// thread (the exact mode's is 132).
typedef half4 level_t;

static inline level_t level_from_rgba8(uint word) {
    return level_t(float4(as_type<uchar4>(word)) / 255.0f);
}

static inline level_t level_source(uint cov, uint o, uint color) {
    float s = float(cov * o) / 16581375.0f;
    return level_t(float4(as_type<uchar4>(color)) * s);
}

static inline level_t level_over(level_t src, level_t dst) {
    return src + dst * (1.0h - src.a);
}

static inline level_t level_scale(level_t t, uint f) {
    return t * half(float(f) / 255.0f);
}

static inline uint level_to_rgba8(level_t l) {
    return as_type<uint>(uchar4(rint(clamp(float4(l), 0.0f, 1.0f) * 255.0f)));
}

#else

// The exact mode.
typedef uchar4 level_t;

// A colour given as an RGBA8 word: its bytes in memory r, g, b, a.
static inline level_t level_from_rgba8(uint word) {
    return as_type<uchar4>(word);
}

// R38: the source colour of an instance with coverage `cov`, opacity `o`
// and colour `color` (RGBA8).
static inline level_t level_source(uint cov, uint o, uint color) {
    uint s = div255(cov * o);
    return level_t(div255(uint4(level_from_rgba8(color)) * s));
}

// R39: `src` composited onto `dst`.
static inline level_t level_over(level_t src, level_t dst) {
    uint inv = 255u - uint(src.a);
    return level_t(uint4(src) + div255(uint4(dst) * inv));
}

// R40 step 4: `t` scaled by the factor `f`.
static inline level_t level_scale(level_t t, uint f) {
    return level_t(div255(uint4(t) * f));
}

// The level stored as an RGBA8 word.
static inline uint level_to_rgba8(level_t l) {
    return as_type<uint>(l);
}

#endif

// The coverage, under `rule`, of raster column `i` in row `r` of the tile
// whose record starts at word `rec` (R31): V = 64·(carry + the covers of
// the row's entries in the tile at or left of `i`) − area(i), read from
// the entries' running sums. At most T entries are walked.
static inline uint record_coverage(device const uint* records,
                                   uint rec,
                                   uint r,
                                   device const Entry* entries,
                                   uint rule,
                                   int i,
                                   uint t) {
    uint row = rec + RECORD_HEAD_WORDS + RECORD_ROW_WORDS * r;
    uint first = records[row];
    uint n = min(records[row + 1u], t);
    int p = int(records[row + 2u]);
    int a = 0;
    uint e = 0u;
    for (; e < n; ++e) {
        Entry entry = entries[first + e];
        if (entry.i >= i) {
            break;
        }
        p = entry.prefix;
    }
    if (e < n) {
        Entry entry = entries[first + e];
        if (entry.i == i) {
            p = entry.prefix;
            a = entry.area;
        }
    }
    return coverage(p, a, rule);
}

// Sets the counts buffer's error word: a push beyond MAX_LEVELS levels or a
// clip key deeper than the stack.
static inline void set_error(device atomic_uint* counts) {
    atomic_store_explicit(&counts[COUNT_ERROR], 1u, memory_order_relaxed);
}

// The ancestor at depth `d` of group `g` (whose depth is at least `d`), or
// `g` itself at its own depth. At most MAX_LEVELS steps.
static inline uint ancestor_at(device const GroupRow* groups, uint g, uint d) {
    for (uint s = 0u; s < MAX_LEVELS && groups[g].depth > d; ++s) {
        g = groups[g].parent;
    }
    return g;
}

// One threadgroup per damaged tile, one thread per pixel: R40 over the
// tile's sorted keys on the pixel's own stack of at most MAX_LEVELS
// levels. The open groups are the chain of the innermost one, `cur`, the
// same at every pixel; each pixel keeps, per open group's depth, its
// factor f_g, which says whether it pushed (below 255) or passed the
// group through. A clip key remembers its group and record for its
// group's depth; opening a clipped group takes c_g from that record if it
// is the group's, and 0 otherwise. Writes the pixel's value into the
// target, or, on a push beyond MAX_LEVELS levels, sets the error word and
// writes nothing. Writes nothing when the count buffer's total exceeds
// the keys given (an overflowed pass).
//
// The stack is in thread memory rather than threadgroup memory: in the
// exact mode MAX_LEVELS (33) levels of 4 bytes for 256 threads is 33 KB,
// above the 32 KB a threadgroup has.
kernel void composite(device const ulong* keys [[buffer(0)]],
                      device const TileRange* ranges [[buffer(1)]],
                      device const uint* records [[buffer(2)]],
                      device const Entry* entries [[buffer(3)]],
                      device const RasterHeader* headers [[buffer(4)]],
                      device const InstanceRow* instances [[buffer(5)]],
                      device const GroupRow* groups [[buffer(6)]],
                      device const uint* damaged [[buffer(7)]],
                      constant CompositeParams& p [[buffer(8)]],
                      device atomic_uint* counts [[buffer(9)]],
                      device uint* target [[buffer(10)]],
                      // <images>
                      device const ImageHead* image_rows [[buffer(11)]],
                      device const uint* image_pool [[buffer(12)]],
                      // </images>
                      uint tile_index [[threadgroup_position_in_grid]],
                      uint pixel [[thread_position_in_threadgroup]]) {
    if (atomic_load_explicit(&counts[COUNT_TOTAL], memory_order_relaxed) > p.keys) {
        return;
    }
    uint t = p.tile;
    uint word = damaged[tile_index];
    uint tx = (word >> TILE_TX_SHIFT) & TILE_TX_MASK;
    uint ty = (word >> TILE_TY_SHIFT) & TILE_TY_MASK;
    uint r = pixel / t;
    uint c = pixel % t;
    int x = int(tx * t + c);
    int y = int(ty * t + r);
    if (uint(x) >= p.width || uint(y) >= p.height) {
        return;
    }
    TileRange range = ranges[(ty - p.ty0) * p.box_width + (tx - p.tx0)];
    uint end = min(range.end, p.keys);
    uint words = RECORD_HEAD_WORDS + RECORD_ROW_WORDS * t;

    level_t levels[MAX_LEVELS];
    uint len = 1u;
    levels[0] = level_from_rgba8(p.background);
    // Per depth: the factor of the open group at that depth, and the group
    // and record of the last clip key seen for that depth (group 0, the
    // root, which has no clip key, when none).
    uchar factors[MAX_LEVELS];
    uint clip_group[MAX_LEVELS];
    uint clip_record[MAX_LEVELS];
    for (uint d = 0u; d < MAX_LEVELS; ++d) {
        clip_group[d] = 0u;
    }
    // The innermost open group; 0 when none is open.
    uint cur = 0u;

    for (uint k = range.start; k < end; ++k) {
        ulong key = keys[k];
        uint rec = uint((key >> KEY_RECORD_SHIFT) & KEY_RECORD_MASK) * words;
        uint index = (records[rec] >> WHO_INDEX_SHIFT) & WHO_INDEX_MASK;
        uint slot = p.slot_bits == 0u ? SLOT_INSTANCE : uint((key >> p.slot_shift) & 1ul);
        if (slot == SLOT_CLIP) {
            uint depth = groups[index].depth;
            if (depth >= MAX_LEVELS) {
                set_error(counts);
                return;
            }
            clip_group[depth] = index;
            clip_record[depth] = rec;
            continue;
        }
        InstanceRow ins = instances[index];
        uint g = ins.group;
        uint dg = groups[g].depth;

        // Step 2a: while the open groups are not a prefix of C_k, that is
        // while `cur` is not g's ancestor at its own depth, close `cur`.
        for (uint s = 0u; s < MAX_LEVELS && cur != ancestor_at(groups, g, groups[cur].depth); ++s) {
            GroupRow row = groups[cur];
            uint f = factors[row.depth - 1u];
            if (f != 255u) {
                len -= 1u;
                levels[len - 1u] = level_over(level_scale(levels[len], f), levels[len - 1u]);
            }
            cur = row.parent;
        }

        // Step 2b: open the rest of C_k, outermost first.
        for (uint s = 0u; s < MAX_LEVELS && groups[cur].depth < dg; ++s) {
            uint d = groups[cur].depth + 1u;
            if (d > MAX_LEVELS) {
                set_error(counts);
                return;
            }
            uint next = ancestor_at(groups, g, d);
            GroupRow row = groups[next];
            uint cg = 255u;
            if (row.clip_header != NO_CLIP) {
                if (d < MAX_LEVELS && clip_group[d] == next) {
                    int i = int(uint(x) - uint(row.clip_dx));
                    cg = record_coverage(records, clip_record[d], r, entries,
                                         headers[row.clip_header].rule, i, t);
                } else {
                    // No clip key here: the clip covers nothing in the tile.
                    cg = 0u;
                }
            }
            uint f = div255(cg * row.opacity);
            if (f != 255u) {
                if (len >= MAX_LEVELS) {
                    set_error(counts);
                    return;
                }
                levels[len] = level_t(0);
                len += 1u;
            }
            factors[d - 1u] = uchar(f);
            cur = next;
        }

        // Step 2c, R37 to R39.
        if (y < ins.clip_y0 || y >= ins.clip_y1 || x < ins.clip_x0 || x >= ins.clip_x1) {
            continue;
        }
        int i = int(uint(x) - uint(ins.dx));
        uint cov = record_coverage(records, rec, r, entries, headers[ins.header].rule, i, t);
        if (cov == 0u) {
            continue;
        }
        // <images>
        if (ins.reserved0 != 0u) {
            // R38 for an instance with a paint: a colour image's value takes
            // the place of the instance's colour, a coverage image's scales
            // the coverage. The instance's own colour is in the paint's row.
            PaintRow paint = paint_row(image_rows, ins.reserved0 - 1u);
            uint4 value = paint_value(image_rows, image_pool, paint, x, y);
            if ((paint.form & PAINT_COVERAGE) != 0u) {
                cov = div255(cov * value.x);
                ins.color = paint.color;
            } else {
                ins.color = as_type<uint>(uchar4(value));
            }
        }
        // </images>
        level_t src = level_source(cov, ins.opacity, ins.color);
        levels[len - 1u] = level_over(src, levels[len - 1u]);
    }

    // Step 3: close every open group, innermost first.
    for (uint s = 0u; s < MAX_LEVELS && cur != 0u; ++s) {
        GroupRow row = groups[cur];
        uint f = factors[row.depth - 1u];
        if (f != 255u) {
            len -= 1u;
            levels[len - 1u] = level_over(level_scale(levels[len], f), levels[len - 1u]);
        }
        cur = row.parent;
    }
    target[uint(y) * p.width + uint(x)] = level_to_rgba8(levels[0]);
}
