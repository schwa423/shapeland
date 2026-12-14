// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The first version's kernels (design/004, "Algorithm"): for the indirect
// form a one-thread setup that reads the count, then per pass a count, a
// scan in four dispatches, and a scatter. One thread owns one block of
// keys and processes them in input order, so no kernel needs atomics or
// threadgroup memory, and no thread waits on another.
//
// `sort_scatter_ranked` is the second version's scatter: one threadgroup
// owns one block and its threads rank the block's keys together (the
// crate's README, "Ranking by the threadgroup"). It uses threadgroup
// memory and barriers within its threadgroup, and no atomics.
// `sort_count_grouped` is a count with one threadgroup per block, which
// writes the same table as `sort_count` using threadgroup atomics.
//
// The table has one row of 256 counts per block: entry `block * 256 +
// digit`. Every loop runs a number of times fixed before it starts: 256,
// a block's key count, a scan chunk's row count (at most SCAN_MAX_ROWS),
// or a chunk count (and in the ranking scatter a round count, a
// SIMD-group count or a digit width). The setup kernel has no loop.
//
// `src/metal.rs` prepends `#define SCAN_MIN_ROWS <rows>u` and `#define
// SCAN_MAX_ROWS <rows>u` to this source, and for the ranking scatter's
// staged write-out `#define RANK_STAGE_KEYS <block size>u` and `#define
// RANK_STAGE_ROUNDS <rounds>u`.

#include <metal_stdlib>
using namespace metal;

#define RADIX 256u

// The sizes that follow from the count. Matches `Sizes` in
// `src/metal.rs`. The direct form passes them from the CPU; the indirect
// form binds the first words of the control buffer `sort_setup` wrote.
struct Sizes {
    uint count;      // keys sorted, at most 2^28
    uint block_size; // keys per block
    uint blocks;     // ceil(count / block_size)
    uint chunks;     // ceil(blocks / rows)
    uint rows;       // table rows per scan chunk, scan_rows(blocks)
};

// One pass's digit, which does not depend on the count. Matches
// `DigitParams` in `src/metal.rs`.
struct DigitParams {
    uint shift; // the digit's lowest bit, 0 to 63
    uint mask;  // 2^width - 1, width 1 to 8
};

// The indirect form's setup parameters. Matches `SetupParams` in
// `src/metal.rs`.
struct SetupParams {
    uint max_count;   // the caller's maximum count, at most 2^28
    uint block_size;  // keys per block, 1 to 2^32 - 1
    uint group_width; // threads per threadgroup of the later dispatches
};

// The control buffer `sort_setup` writes, in 32-bit words: the `Sizes`
// (5 words), then three `MTLDispatchThreadgroupsIndirectArguments` (three
// threadgroup counts each): one thread per block, one thread per table
// column of each scan chunk, and one threadgroup per block. Matches the
// `CONTROL_*` constants in `src/metal.rs`.
#define CONTROL_BLOCK_GROUPS 5u
#define CONTROL_CHUNK_GROUPS 8u
#define CONTROL_BLOCK_THREADGROUPS 11u

// ceil(n / d) for d > 0, without forming n + d - 1, which can overflow.
static uint div_ceil(uint n, uint d) {
    return n / d + (n % d != 0 ? 1u : 0u);
}

// The scan's table rows per chunk for `blocks` blocks: the smallest power
// of two, at least SCAN_MIN_ROWS, whose square is at least `blocks`, so
// that one thread's walk down a chunk's rows and `sort_scan_chunks`'
// walk over the chunks are both at most that long. Matches `scan_rows`
// in `src/metal.rs`. At most 2^28 blocks give at most 2^14 rows and at
// most 2^14 chunks; the result is clamped to SCAN_MAX_ROWS.
static uint scan_rows(uint blocks) {
    // ceil(log2(blocks)), 0 for 0 or 1 block.
    uint bits = blocks > 1u ? 32u - clz(blocks - 1u) : 0u;
    return min(max(1u << ((bits + 1u) / 2u), SCAN_MIN_ROWS), SCAN_MAX_ROWS);
}

// Setup, one thread: reads the count, clamps it to the caller's maximum,
// and writes the control buffer. Each dispatch it sizes has at least one
// threadgroup; threads past the work return early.
kernel void sort_setup(device const uint *count [[buffer(0)]],
                       device uint *control [[buffer(1)]],
                       constant SetupParams &p [[buffer(2)]],
                       uint id [[thread_position_in_grid]]) {
    if (id != 0) {
        return;
    }
    uint n = min(count[0], p.max_count);
    uint blocks = div_ceil(n, p.block_size);
    uint rows = scan_rows(blocks);
    uint chunks = div_ceil(blocks, rows);
    control[0] = n;
    control[1] = p.block_size;
    control[2] = blocks;
    control[3] = chunks;
    control[4] = rows;
    control[CONTROL_BLOCK_GROUPS] = max(1u, div_ceil(blocks, p.group_width));
    control[CONTROL_BLOCK_GROUPS + 1] = 1;
    control[CONTROL_BLOCK_GROUPS + 2] = 1;
    // chunks <= rows <= SCAN_MAX_ROWS (2^14), so chunks * RADIX <= 2^22.
    control[CONTROL_CHUNK_GROUPS] = max(1u, div_ceil(chunks * RADIX, p.group_width));
    control[CONTROL_CHUNK_GROUPS + 1] = 1;
    control[CONTROL_CHUNK_GROUPS + 2] = 1;
    control[CONTROL_BLOCK_THREADGROUPS] = max(1u, blocks);
    control[CONTROL_BLOCK_THREADGROUPS + 1] = 1;
    control[CONTROL_BLOCK_THREADGROUPS + 2] = 1;
}

// Count: thread `block` writes its block's row of 256 digit counts.
kernel void sort_count(device const ulong *keys [[buffer(0)]],
                       device uint *table [[buffer(1)]],
                       constant Sizes &p [[buffer(2)]],
                       constant DigitParams &g [[buffer(3)]],
                       uint block [[thread_position_in_grid]]) {
    if (block >= p.blocks) {
        return;
    }
    device uint *row = table + ulong(block) * RADIX;
    for (uint d = 0; d < RADIX; ++d) {
        row[d] = 0;
    }
    // block < blocks, so start < count and the product does not overflow.
    uint start = block * p.block_size;
    uint n = min(p.block_size, p.count - start);
    for (uint i = 0; i < n; ++i) {
        ulong key = keys[start + i];
        row[uint((key >> g.shift) & ulong(g.mask))] += 1;
    }
}

// Adds `valid` keys' digit `d` to `counts[d]` for one SIMD-group: when
// every valid lane has the same digit, lane 0 adds their number once;
// otherwise each valid lane adds 1. Valid lanes are a prefix of the
// SIMD-group, so lane 0 is valid when any is. Every lane of the
// SIMD-group calls it.
static void count_add_digit(threadgroup atomic_uint *counts, uint d, bool valid, uint lane) {
    uint first = simd_broadcast(d, 0);
    if (simd_all(!valid || d == first)) {
        uint c = popcount(uint(ulong(simd_ballot(valid))));
        if (lane == 0 && c != 0) {
            atomic_fetch_add_explicit(&counts[d], c, memory_order_relaxed);
        }
    } else if (valid) {
        atomic_fetch_add_explicit(&counts[d], 1u, memory_order_relaxed);
    }
}

// Count by the threadgroup: threadgroup `block` writes its block's row of
// 256 digit counts, the row `sort_count` writes. Its threads take the
// block's keys in rounds of one key per thread (key `r * threads + tid`
// in round `r`) and count digits with threadgroup atomics; the row is
// written once, after a barrier. No atomics on device memory. The
// threadgroup has a multiple of 32 threads.
kernel void sort_count_grouped(device const ulong *keys [[buffer(0)]],
                               device uint *table [[buffer(1)]],
                               constant Sizes &p [[buffer(2)]],
                               constant DigitParams &g [[buffer(3)]],
                               uint block [[threadgroup_position_in_grid]],
                               uint tid [[thread_index_in_threadgroup]],
                               uint threads [[threads_per_threadgroup]],
                               uint lane [[thread_index_in_simdgroup]]) {
    threadgroup atomic_uint local[RADIX];

    // The same for every thread of the threadgroup, so either all return
    // or none does.
    if (block >= p.blocks) {
        return;
    }
    for (uint d = tid; d < RADIX; d += threads) {
        atomic_store_explicit(&local[d], 0u, memory_order_relaxed);
    }
    threadgroup_barrier(mem_flags::mem_threadgroup);

    // block < blocks, so start < count.
    uint start = block * p.block_size;
    uint n = min(p.block_size, p.count - start);
    uint rounds = div_ceil(n, threads);
    for (uint r = 0; r < rounds; ++r) {
        uint i = r * threads + tid;
        bool valid = i < n;
        ulong key = valid ? keys[start + i] : 0;
        uint d = uint((key >> g.shift) & ulong(g.mask));
        count_add_digit(local, d, valid, lane);
    }
    threadgroup_barrier(mem_flags::mem_threadgroup);

    device uint *row = table + ulong(block) * RADIX;
    for (uint d = tid; d < RADIX; d += threads) {
        row[d] = atomic_load_explicit(&local[d], memory_order_relaxed);
    }
}

// Scan, dispatch 1 of 4: thread `chunk * 256 + d` sums column `d` over
// the chunk's rows (`p.rows` rows, at most SCAN_MAX_ROWS, fewer in the
// last chunk) into `chunk_totals`.
kernel void sort_scan_reduce(device const uint *table [[buffer(0)]],
                             device uint *chunk_totals [[buffer(1)]],
                             constant Sizes &p [[buffer(2)]],
                             uint id [[thread_position_in_grid]]) {
    uint chunk = id / RADIX;
    uint d = id % RADIX;
    if (chunk >= p.chunks) {
        return;
    }
    uint chunk_rows = min(p.rows, SCAN_MAX_ROWS);
    uint first = chunk * chunk_rows;
    uint rows = min(chunk_rows, p.blocks - first);
    uint sum = 0;
    for (uint r = 0; r < rows; ++r) {
        sum += table[ulong(first + r) * RADIX + d];
    }
    chunk_totals[ulong(chunk) * RADIX + d] = sum;
}

// Scan, dispatch 2 of 4: thread `d` turns column `d` of `chunk_totals`
// into an exclusive prefix sum over chunks, and writes the column's total
// to `digit_totals[d]`.
kernel void sort_scan_chunks(device uint *chunk_totals [[buffer(0)]],
                             device uint *digit_totals [[buffer(1)]],
                             constant Sizes &p [[buffer(2)]],
                             uint d [[thread_position_in_grid]]) {
    if (d >= RADIX) {
        return;
    }
    uint running = 0;
    for (uint c = 0; c < p.chunks; ++c) {
        ulong i = ulong(c) * RADIX + d;
        uint n = chunk_totals[i];
        chunk_totals[i] = running;
        running += n;
    }
    digit_totals[d] = running;
}

// Scan, dispatch 3 of 4: one thread turns the 256 digit totals into an
// exclusive prefix sum, each digit's first output position.
kernel void sort_scan_digits(device uint *digit_totals [[buffer(0)]],
                             uint id [[thread_position_in_grid]]) {
    if (id != 0) {
        return;
    }
    uint running = 0;
    for (uint d = 0; d < RADIX; ++d) {
        uint n = digit_totals[d];
        digit_totals[d] = running;
        running += n;
    }
}

// Scan, dispatch 4 of 4: thread `chunk * 256 + d` rewrites column `d` of
// the chunk's rows as output positions, starting from the digit's first
// position plus the keys with digit `d` in earlier chunks.
kernel void sort_scan_down(device uint *table [[buffer(0)]],
                           device const uint *chunk_totals [[buffer(1)]],
                           device const uint *digit_starts [[buffer(2)]],
                           constant Sizes &p [[buffer(3)]],
                           uint id [[thread_position_in_grid]]) {
    uint chunk = id / RADIX;
    uint d = id % RADIX;
    if (chunk >= p.chunks) {
        return;
    }
    uint chunk_rows = min(p.rows, SCAN_MAX_ROWS);
    uint first = chunk * chunk_rows;
    uint rows = min(chunk_rows, p.blocks - first);
    uint running = digit_starts[d] + chunk_totals[ulong(chunk) * RADIX + d];
    for (uint r = 0; r < rows; ++r) {
        ulong i = ulong(first + r) * RADIX + d;
        uint n = table[i];
        table[i] = running;
        running += n;
    }
}

// Scatter: thread `block` reads its keys in input order and writes each
// to its digit's next position. The block's row of the table is its
// cursor and is advanced in place. A position at or past `count`, which
// a correct table never holds, is not written.
kernel void sort_scatter(device const ulong *src [[buffer(0)]],
                         device ulong *dst [[buffer(1)]],
                         device uint *table [[buffer(2)]],
                         constant Sizes &p [[buffer(3)]],
                         constant DigitParams &g [[buffer(4)]],
                         uint block [[thread_position_in_grid]]) {
    if (block >= p.blocks) {
        return;
    }
    device uint *next = table + ulong(block) * RADIX;
    uint start = block * p.block_size;
    uint n = min(p.block_size, p.count - start);
    for (uint i = 0; i < n; ++i) {
        ulong key = src[start + i];
        uint d = uint((key >> g.shift) & ulong(g.mask));
        uint position = next[d];
        if (position < p.count) {
            dst[position] = key;
        }
        next[d] = position + 1;
    }
}

// Lanes in a SIMD-group, and the most SIMD-groups in a threadgroup of
// the ranking scatter. Match `SIMD_WIDTH` and `MAX_RANK_THREADS / 32` in
// `src/model.rs`; `src/metal.rs` checks that the pipeline's SIMD-groups
// are this wide.
#define RANK_SIMD 32u
#define RANK_MAX_SIMDS 8u

// With the ranking scatter's staged write-out, 64-bit words of threadgroup
// memory that hold its two count arrays and then the block's staged keys.
#ifdef RANK_STAGE_KEYS
#define RANK_COUNT_WORDS (2u * RANK_MAX_SIMDS * RADIX * 2u / 8u)
#define RANK_STAGE_WORDS (RANK_STAGE_KEYS > RANK_COUNT_WORDS ? RANK_STAGE_KEYS : RANK_COUNT_WORDS)
#endif

// The ranking scatter: threadgroup `block` writes its block's keys to
// `table[block][digit] + rank`, where `rank` is the key's stable rank
// among the block's keys with its digit. The threadgroup has a multiple
// of RANK_SIMD threads, at most RANK_SIMD * RANK_MAX_SIMDS; blocks hold at
// most 2^16 keys. Keys are taken in rounds of one per thread: in round
// `r`, lane `lane` of SIMD-group `simd` takes the block's key
// `r * threads + simd * RANK_SIMD + lane`.
//
// Per round: (1) SIMD-group ballots, one per digit bit, give each lane the
// lanes of its SIMD-group with its digit; its rank there is how many of
// them are below it, and the lowest of them writes their number to
// `counts[simd][digit]`. (2) For each digit, one thread turns the column
// `counts[.][digit]` into an exclusive prefix in SIMD-group order,
// starting from `seen[digit]`, the keys with that digit in earlier
// rounds, and adds the column's total to `seen[digit]`. (3) Each key is
// written. Two count arrays alternate between rounds: the one the next
// round uses is cleared in step (2), after every thread has passed the
// barrier that follows the previous round's reads of it.
//
// With RANK_STAGE_KEYS defined (blocks of at most that many keys, in at
// most RANK_STAGE_ROUNDS rounds), step (3) keeps each key and its rank in
// the thread's arrays instead, and after the last round the block is
// written out staged: each key is placed in threadgroup memory at its
// local sorted position (its digit's first position within the block plus
// its rank), then thread `tid` writes local positions `tid`, `tid +
// threads`, ..., each to its digit's `table` entry plus its distance from
// the digit's first local position. The order is stable because a key's
// local position is its digit's start within the block plus its stable
// rank among the block's keys with that digit, so local positions order
// the block's keys by digit and, within a digit, by input order; each
// digit's run keeps that order on its way to `table[block][digit]`, and
// every key reaches the position the unstaged write gives it.
kernel void sort_scatter_ranked(device const ulong *src [[buffer(0)]],
                                device ulong *dst [[buffer(1)]],
                                device const uint *table [[buffer(2)]],
                                constant Sizes &p [[buffer(3)]],
                                constant DigitParams &g [[buffer(4)]],
                                uint block [[threadgroup_position_in_grid]],
                                uint tid [[thread_index_in_threadgroup]],
                                uint threads [[threads_per_threadgroup]],
                                uint simd [[simdgroup_index_in_threadgroup]],
                                uint lane [[thread_index_in_simdgroup]]) {
    threadgroup uint base[RADIX];
    threadgroup uint seen[RADIX];
#ifdef RANK_STAGE_KEYS
    // The ranking's two count arrays, then, once the ranking is done, the
    // block's keys at their local sorted positions, in the same memory.
    // The two views are used only in phases separated by a
    // threadgroup_barrier: every `counts` access ends before a barrier
    // that precedes the first `stage` store. That separation is what makes
    // the reuse safe; keep it when editing either phase.
    threadgroup ulong stage[RANK_STAGE_WORDS];
    threadgroup ushort(*counts)[RANK_MAX_SIMDS * RADIX] =
        reinterpret_cast<threadgroup ushort(*)[RANK_MAX_SIMDS * RADIX]>(stage);
#else
    threadgroup ushort counts[2][RANK_MAX_SIMDS * RADIX];
#endif
#ifdef RANK_STAGE_KEYS
    // Each digit's first position within the block.
    threadgroup uint first[RADIX];
    // The block's keys in each group of RANK_SIMD digits.
    threadgroup uint group_totals[RADIX / RANK_SIMD];
    ulong keys[RANK_STAGE_ROUNDS];
    uint ranks[RANK_STAGE_ROUNDS];
#endif

    // The same for every thread of the threadgroup, so either all return
    // or none does.
    if (block >= p.blocks) {
        return;
    }
    uint simds = threads / RANK_SIMD;
    uint start = block * p.block_size;
    uint n = min(p.block_size, p.count - start);
    device const uint *row = table + ulong(block) * RADIX;
    for (uint d = tid; d < RADIX; d += threads) {
        base[d] = row[d];
        seen[d] = 0;
    }
    for (uint j = tid; j < simds * RADIX; j += threads) {
        counts[0][j] = 0;
    }
    threadgroup_barrier(mem_flags::mem_threadgroup);

#ifdef RANK_STAGE_KEYS
    // The block size is at most RANK_STAGE_ROUNDS * threads.
    uint rounds = min(div_ceil(n, threads), RANK_STAGE_ROUNDS);
#else
    uint rounds = div_ceil(n, threads);
#endif
    uint width = popcount(g.mask);
    uint below = (1u << lane) - 1u;
    for (uint r = 0; r < rounds; ++r) {
        threadgroup ushort *now = counts[r & 1u];
        threadgroup ushort *next = counts[(r & 1u) ^ 1u];
        uint i = r * threads + simd * RANK_SIMD + lane;
        bool valid = i < n;
        ulong key = valid ? src[start + i] : 0;
        uint d = uint((key >> g.shift) & ulong(g.mask));

        // (1) Lanes of this SIMD-group holding a key with digit `d`.
        uint same = uint(ulong(simd_ballot(valid)));
        for (uint b = 0; b < width; ++b) {
            bool bit = ((d >> b) & 1u) != 0;
            uint set = uint(ulong(simd_ballot(bit)));
            same &= bit ? set : ~set;
        }
        uint rank = popcount(same & below);
        if (valid && rank == 0) {
            now[simd * RADIX + d] = ushort(popcount(same));
        }
        threadgroup_barrier(mem_flags::mem_threadgroup);

        // (2) Each digit's column, in SIMD-group order.
        for (uint e = tid; e < RADIX; e += threads) {
            uint running = seen[e];
            for (uint s = 0; s < simds; ++s) {
                uint c = now[s * RADIX + e];
                now[s * RADIX + e] = ushort(running);
                running += c;
            }
            seen[e] = running;
        }
        for (uint j = tid; j < simds * RADIX; j += threads) {
            next[j] = 0;
        }
        threadgroup_barrier(mem_flags::mem_threadgroup);

#ifdef RANK_STAGE_KEYS
        // (3) Keep the key and its rank among the block's keys with its
        // digit.
        keys[r] = key;
        ranks[r] = uint(now[simd * RADIX + d]) + rank;
#else
        // (3) A position at or past `count`, which a correct table never
        // holds, is not written.
        if (valid) {
            uint position = base[d] + uint(now[simd * RADIX + d]) + rank;
            if (position < p.count) {
                dst[position] = key;
            }
        }
#endif
    }

#ifdef RANK_STAGE_KEYS
    // `seen` holds the block's count of each digit (complete after the last
    // round's barrier). Each digit's first local position is the exclusive
    // prefix of the counts: within each group of RANK_SIMD digits by one
    // SIMD-group, then the totals of the groups before it.
    for (uint c = simd; c < RADIX / RANK_SIMD; c += simds) {
        uint v = seen[c * RANK_SIMD + lane];
        first[c * RANK_SIMD + lane] = simd_prefix_exclusive_sum(v);
        uint total = simd_sum(v);
        if (lane == 0) {
            group_totals[c] = total;
        }
    }
    threadgroup_barrier(mem_flags::mem_threadgroup);
    for (uint e = tid; e < RADIX; e += threads) {
        uint before = 0;
        for (uint c = 0; c < e / RANK_SIMD; ++c) {
            before += group_totals[c];
        }
        first[e] += before;
    }
    threadgroup_barrier(mem_flags::mem_threadgroup);
    for (uint r = 0; r < rounds; ++r) {
        uint i = r * threads + simd * RANK_SIMD + lane;
        if (i < n) {
            uint d = uint((keys[r] >> g.shift) & ulong(g.mask));
            uint slot = first[d] + ranks[r];
            if (slot < RANK_STAGE_KEYS) {
                stage[slot] = keys[r];
            }
        }
    }
    // Each digit's output position less its first local position; the
    // sum below wraps back into range.
    for (uint e = tid; e < RADIX; e += threads) {
        base[e] -= first[e];
    }
    threadgroup_barrier(mem_flags::mem_threadgroup);

    // Local position `i` holds the block's key of sorted rank `i`. A
    // position at or past `count`, which a correct table never gives, is
    // not written.
    for (uint r = 0; r < rounds; ++r) {
        uint i = r * threads + tid;
        if (i < n) {
            ulong key = stage[i];
            uint d = uint((key >> g.shift) & ulong(g.mask));
            uint position = base[d] + i;
            if (position < p.count) {
                dst[position] = key;
            }
        }
    }
#endif
}
