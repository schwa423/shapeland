// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The look-back path (the crate's README, "Look-back with Decoupled
// Fallback"): an init kernel, one histogram read of the keys for every
// pass, a prefix over digits, and per pass one scatter in which each
// block posts its digit counts, reads what earlier blocks posted, and
// counts an earlier block's keys itself when that block has not posted
// after LB_REREADS re-reads.
//
// Compiled after `src/sort.metal`, whose RADIX, RANK_SIMD,
// RANK_MAX_SIMDS and div_ceil it uses. `src/metal.rs` prepends
// `#define LB_REREADS <n>u`, and `#define LB_TEST 1` for the test variant,
// which alone has the fault switches and the extra counters. For blocks
// above 1024 keys it prepends `#define LB_MAX_ROUNDS <rounds>u`, and for
// the scatter's other orders `#define LB_ORDER 1` (count the block's
// digits first, then rank, then post) or `#define LB_ORDER 2` (count,
// post, then rank); without it the order is rank, then post. For the
// staged write-out it prepends `#define LB_STAGE_KEYS <block size>u`.
//
// Every loop runs a number of times fixed before it starts: 256 digits,
// at most 8 passes, a tile's or a block's rounds, a grid-stride range of
// the status array, at most LB_REREADS re-reads, and in the look-back at
// most `block` visits. No thread waits for another threadgroup: a word
// still not posted after the re-reads is computed from the pass's input.
// All atomics are 32-bit and relaxed: load, store, add, exchange and max.

// A status word: the state in the top 2 bits, a count in the low 30.
#define LB_AGGREGATE (1u << 30)
#define LB_INCLUSIVE (2u << 30)
#define LB_COUNT_MASK (LB_AGGREGATE - 1u)

// A block of the scatter holds at most LB_MAX_ROUNDS keys per thread,
// and a thread owns at most LB_MAX_OWNED digits (threadgroups of at
// least RANK_SIMD threads).
#ifndef LB_MAX_ROUNDS
#define LB_MAX_ROUNDS 4u
#endif
#define LB_MAX_OWNED (RADIX / RANK_SIMD)

// With the staged write-out, 64-bit words of threadgroup memory that hold
// the ranking's two count arrays and then the block's staged keys.
#ifdef LB_STAGE_KEYS
#define LB_COUNT_WORDS (2u * RANK_MAX_SIMDS * RADIX * 2u / 8u)
#define LB_STAGE_WORDS (LB_STAGE_KEYS > LB_COUNT_WORDS ? LB_STAGE_KEYS : LB_COUNT_WORDS)
#endif

// The order of a scatter block's steps: 0 ranks its keys, then posts its
// counts from the ranking; 1 first reads its keys and counts their digits
// with threadgroup atomics, then ranks, then posts the counted values; 2
// counts, posts the counted values, then ranks. In every order the walk
// back and the writes follow.
#ifndef LB_ORDER
#define LB_ORDER 0
#endif

// Keys per histogram tile, and the most passes.
#define LB_HIST_KEYS 8192u
#define LB_MAX_PASSES 8u

// Words of the control buffer the init kernels write: `LbSizes`, then
// the threadgroup counts of the histogram (one per tile) and of the
// scatter (one per block), each as
// `MTLDispatchThreadgroupsIndirectArguments`. Matches `LB_CONTROL_*` in
// `src/metal.rs`.
#define LB_CONTROL_HIST_GROUPS 4u
#define LB_CONTROL_SCATTER_GROUPS 7u

// Counter words. Matches `LB_COUNTER_*` in `src/metal.rs`, which reads
// every word but `LB_SPIN`, the busy loop's word that stays zero.
#define LB_STARTED 0u
#define LB_COMPLETED 1u
#define LB_INSERTIONS 2u
#define LB_FOUND 3u
#define LB_MISMATCHES 4u
#define LB_REREAD_COUNT 5u
#define LB_EXHAUSTED 6u
#define LB_WAITS 7u
#define LB_SPIN 8u
#define LB_VISITS 9u
#define LB_COUNTERS 16u
#ifdef LB_TEST
// Block-passes in which the test variant's busy loop ran; matches
// `LB_COUNTER_DELAYS` in `src/metal.rs`.
#define LB_DELAYS 10u
#endif

// Fault flags by block index (test variant). Match `FAULT_*` in
// `src/model.rs`.
#define LB_FAULT_WITHHOLD 1u
#define LB_FAULT_DELAY 2u
#define LB_FAULT_DELAY_PARTIAL 4u
#define LB_FAULT_DIGIT0_ONLY 8u
#ifdef LB_TEST
// The block posts its count plus one as its aggregate for every digit, and
// compares the word it replaces with that value.
#define LB_FAULT_POST_PLUS_ONE 16u
#endif

struct LbSizes {
    uint count;      // keys sorted, at most 2^28
    uint block_size; // keys per block of the scatter, 1 to 8192
                     // (MAX_LARGE_LOOKBACK_BLOCK; above 1024 with
                     // LB_MAX_ROUNDS rounds)
    uint blocks;     // ceil(count / block_size)
    uint tiles;      // ceil(count / LB_HIST_KEYS)
};

struct LbInitParams {
    uint count;      // the direct form's count
    uint max_count;  // the indirect form's clamp
    uint block_size;
};

struct LbDigits {
    uint lo;     // the lowest sorted bit
    uint passes; // ceil((64 - lo) / 8), 1 to 8
};

struct LbPass {
    uint shift;  // the pass's digit's lowest bit
    uint mask;   // 2^width - 1
    uint pass;   // the pass's index
    uint parity; // which status array the pass uses: pass % 2
};

#ifdef LB_TEST
struct LbTest {
    uint delay; // iterations of a fault's busy loop
};
#endif

static uint lb_state(uint word) {
    return word & ~LB_COUNT_MASK;
}

// Reads another block's status word as an atomic add of zero, which
// leaves the word unchanged and returns its latest value. On the M1 Max
// this was built on, re-reading a word with `atomic_load_explicit` (with
// or without `coherent(device)`) mostly kept returning the value of the
// first read: with 64 re-reads, 73% to 84% of block-passes still fell
// back, against 0.1% to 5% with this read (the crate's README).
static uint lb_read(device atomic_uint *word) {
    return atomic_fetch_add_explicit(word, 0u, memory_order_relaxed);
}

// Zeroes the histograms, tickets and counters, and writes the control
// buffer for `n` keys. One threadgroup.
static void lb_init(uint n, uint block_size, device uint *control,
                    device atomic_uint *hist, device atomic_uint *tickets,
                    device atomic_uint *counters, uint tid, uint threads) {
    for (uint i = tid; i < LB_MAX_PASSES * RADIX; i += threads) {
        atomic_store_explicit(&hist[i], 0u, memory_order_relaxed);
    }
    for (uint i = tid; i < LB_MAX_PASSES; i += threads) {
        atomic_store_explicit(&tickets[i], 0u, memory_order_relaxed);
    }
    for (uint i = tid; i < LB_COUNTERS; i += threads) {
        atomic_store_explicit(&counters[i], 0u, memory_order_relaxed);
    }
    if (tid == 0) {
        uint blocks = div_ceil(n, block_size);
        uint tiles = div_ceil(n, LB_HIST_KEYS);
        control[0] = n;
        control[1] = block_size;
        control[2] = blocks;
        control[3] = tiles;
        control[LB_CONTROL_HIST_GROUPS] = max(1u, tiles);
        control[LB_CONTROL_HIST_GROUPS + 1] = 1;
        control[LB_CONTROL_HIST_GROUPS + 2] = 1;
        control[LB_CONTROL_SCATTER_GROUPS] = max(1u, blocks);
        control[LB_CONTROL_SCATTER_GROUPS + 1] = 1;
        control[LB_CONTROL_SCATTER_GROUPS + 2] = 1;
    }
}

kernel void lb_init_direct(device uint *control [[buffer(0)]],
                           device atomic_uint *hist [[buffer(1)]],
                           device atomic_uint *tickets [[buffer(2)]],
                           device atomic_uint *counters [[buffer(3)]],
                           constant LbInitParams &p [[buffer(4)]],
                           uint tid [[thread_index_in_threadgroup]],
                           uint threads [[threads_per_threadgroup]]) {
    lb_init(p.count, p.block_size, control, hist, tickets, counters, tid, threads);
}

// As `lb_init_direct`, with the count read from `count[0]` and clamped
// to the caller's maximum.
kernel void lb_init_indirect(device uint *control [[buffer(0)]],
                             device atomic_uint *hist [[buffer(1)]],
                             device atomic_uint *tickets [[buffer(2)]],
                             device atomic_uint *counters [[buffer(3)]],
                             constant LbInitParams &p [[buffer(4)]],
                             device const uint *count [[buffer(5)]],
                             uint tid [[thread_index_in_threadgroup]],
                             uint threads [[threads_per_threadgroup]]) {
    lb_init(min(count[0], p.max_count), p.block_size, control, hist, tickets, counters,
            tid, threads);
}

// Adds `valid` keys' digit `d` to `counts[d]` for one SIMD-group: when
// every valid lane has the same digit, lane 0 adds their number once.
// Valid lanes are a prefix of the SIMD-group, so lane 0 is valid when any
// is.
static void lb_add_digit(threadgroup atomic_uint *counts, uint d, bool valid, uint lane) {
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

// The histogram: threadgroup `tile` counts every pass's digits of its
// LB_HIST_KEYS keys in threadgroup memory and adds its nonzero counts to
// `hist` (pass `q`'s at `q * RADIX`). The threadgroups together also zero
// the first pass's status array (`blocks * RADIX` words), grid-stride.
// Threadgroups of a multiple of RANK_SIMD threads.
kernel void lb_histogram(device const ulong *keys [[buffer(0)]],
                         device atomic_uint *hist [[buffer(1)]],
                         device atomic_uint *status [[buffer(2)]],
                         constant LbSizes &p [[buffer(3)]],
                         constant LbDigits &g [[buffer(4)]],
                         uint tile [[threadgroup_position_in_grid]],
                         uint tid [[thread_index_in_threadgroup]],
                         uint threads [[threads_per_threadgroup]],
                         uint lane [[thread_index_in_simdgroup]]) {
    threadgroup atomic_uint local[LB_MAX_PASSES * RADIX];

    // The same for every thread of the threadgroup.
    if (tile >= p.tiles) {
        return;
    }
    uint passes = min(g.passes, LB_MAX_PASSES);
    for (uint i = tid; i < passes * RADIX; i += threads) {
        atomic_store_explicit(&local[i], 0u, memory_order_relaxed);
    }
    ulong words = ulong(p.blocks) * RADIX;
    ulong stride = ulong(p.tiles) * threads;
    for (ulong w = ulong(tile) * threads + tid; w < words; w += stride) {
        atomic_store_explicit(&status[w], 0u, memory_order_relaxed);
    }
    threadgroup_barrier(mem_flags::mem_threadgroup);

    // tile < tiles, so start < count.
    uint start = tile * LB_HIST_KEYS;
    uint n = min(LB_HIST_KEYS, p.count - start);
    uint rounds = div_ceil(n, threads);
    for (uint r = 0; r < rounds; ++r) {
        uint i = r * threads + tid;
        bool valid = i < n;
        ulong key = valid ? keys[start + i] : 0;
        for (uint q = 0; q < passes; ++q) {
            uint shift = g.lo + 8u * q;
            uint width = min(8u, 64u - shift);
            uint d = uint((key >> shift) & ulong((1u << width) - 1u));
            lb_add_digit(local + q * RADIX, d, valid, lane);
        }
    }
    threadgroup_barrier(mem_flags::mem_threadgroup);

    for (uint i = tid; i < passes * RADIX; i += threads) {
        uint c = atomic_load_explicit(&local[i], memory_order_relaxed);
        if (c != 0) {
            atomic_fetch_add_explicit(&hist[i], c, memory_order_relaxed);
        }
    }
}

// The offsets: thread `q` turns pass `q`'s histogram into an exclusive
// prefix over digits, in place.
kernel void lb_offsets(device uint *hist [[buffer(0)]],
                       constant LbDigits &g [[buffer(1)]],
                       uint q [[thread_position_in_grid]]) {
    if (q >= min(g.passes, LB_MAX_PASSES)) {
        return;
    }
    uint running = 0;
    for (uint d = 0; d < RADIX; ++d) {
        uint n = hist[q * RADIX + d];
        hist[q * RADIX + d] = running;
        running += n;
    }
}

#ifdef LB_TEST
// A bounded busy loop for the fault switches. Reads a counter word that
// stays zero, so the loads are not removed. Returns the iterations run,
// which the caller records in `delayed_here` when nonzero.
static uint lb_delay(device atomic_uint *counters, uint iterations) {
    uint acc = 0;
    uint done = 0;
    for (uint i = 0; i < iterations; ++i) {
        acc += atomic_load_explicit(&counters[LB_SPIN], memory_order_relaxed);
        done += 1;
    }
    if (acc != 0) {
        atomic_fetch_add_explicit(&counters[LB_SPIN], 0u, memory_order_relaxed);
    }
    return done;
}
#endif

// One pass's scatter: one threadgroup per block, as the crate's README
// describes. `status` holds two arrays of `blocks * RADIX` words; this
// pass uses array `parity` and zeroes its blocks' words of the other.
// `starts` holds each pass's digit starts (`pass * RADIX + digit`).
kernel void lb_scatter(device const ulong *src [[buffer(0)]],
                       device ulong *dst [[buffer(1)]],
                       device atomic_uint *status [[buffer(2)]],
                       device const uint *starts [[buffer(3)]],
                       constant LbSizes &p [[buffer(4)]],
                       constant LbPass &g [[buffer(5)]],
                       device atomic_uint *tickets [[buffer(6)]],
                       device atomic_uint *counters [[buffer(7)]],
#ifdef LB_TEST
                       device const uint *faults [[buffer(8)]],
                       constant LbTest &t [[buffer(9)]],
#endif
                       uint tid [[thread_index_in_threadgroup]],
                       uint threads [[threads_per_threadgroup]],
                       uint simd [[simdgroup_index_in_threadgroup]],
                       uint lane [[thread_index_in_simdgroup]]) {
#ifdef LB_STAGE_KEYS
    // The ranking's two count arrays, then, once the ranking is done, the
    // block's keys at their local sorted positions, in the same memory.
    // The two views are used only in phases separated by a
    // threadgroup_barrier: every `counts` access ends before a barrier
    // that precedes the first `stage` store. That separation is what makes
    // the reuse safe; keep it when editing either phase.
    threadgroup ulong stage[LB_STAGE_WORDS];
    threadgroup ushort(*counts)[RANK_MAX_SIMDS * RADIX] =
        reinterpret_cast<threadgroup ushort(*)[RANK_MAX_SIMDS * RADIX]>(stage);
#else
    threadgroup ushort counts[2][RANK_MAX_SIMDS * RADIX];
#endif
    // The block's count of each digit, then each digit's output start.
    threadgroup uint seen[RADIX];
    // A fallback's counts of an earlier block's digits.
    threadgroup atomic_uint fallback[RADIX];
#if LB_ORDER != 0
    // The block's own digit counts, counted before the ranking.
    threadgroup atomic_uint early[RADIX];
#endif
#ifdef LB_STAGE_KEYS
#if LB_ORDER == 2
    // Each digit's first position within the block, in the memory of
    // `early`. In this order `early` is last read by the post, which
    // precedes the ranking, and `first` is first written by the staging,
    // which follows it. The ranking has at least one round (a block has
    // at least one key) and every round ends with threadgroup_barriers
    // that every thread reaches, so every `early` access ends before a
    // barrier that precedes the first `first` store. That separation is
    // what makes the sharing safe; keep it when editing either phase. In
    // order 1 no barrier separates the post from the staging, so sharing
    // there would rest on each thread posting exactly the digits it
    // stages, which this kernel does not rely on; there the two do not
    // share. Order 0 has no `early`.
    threadgroup uint *first = reinterpret_cast<threadgroup uint *>(early);
#else
    // Each digit's first position within the block.
    threadgroup uint first[RADIX];
#endif
    // The block's keys in each group of RANK_SIMD digits.
    threadgroup uint group_totals[RADIX / RANK_SIMD];
#endif
    // Per look-back visit, in a slot of three: [0] some digit is still
    // not posted, [1] some digit is unresolved, [2] the same after a
    // fallback.
    threadgroup atomic_uint flags[3][3];
    // Found a word already posted, mismatches, insertions, and the test
    // variant's re-reads, exhausted words and waits.
    threadgroup atomic_uint tally[6];
#ifdef LB_TEST
    // Some thread's busy loop ran in this block-pass (LB_DELAYS).
    threadgroup atomic_uint delayed_here;
#endif
    // Blocks the look-back visited (written by thread 0 only).
    uint visits = 0;
    threadgroup uint ticket;

    uint simds = threads / RANK_SIMD;
    if (tid == 0) {
        ticket = atomic_fetch_add_explicit(&tickets[g.pass], 1u, memory_order_relaxed);
    }
    for (uint d = tid; d < RADIX; d += threads) {
        seen[d] = 0;
        atomic_store_explicit(&fallback[d], 0u, memory_order_relaxed);
#if LB_ORDER != 0
        atomic_store_explicit(&early[d], 0u, memory_order_relaxed);
#endif
    }
    for (uint j = tid; j < simds * RADIX; j += threads) {
        counts[0][j] = 0;
    }
    if (tid < 9) {
        atomic_store_explicit(&flags[tid / 3][tid % 3], 0u, memory_order_relaxed);
    }
    if (tid < 6) {
        atomic_store_explicit(&tally[tid], 0u, memory_order_relaxed);
    }
#ifdef LB_TEST
    if (tid == 0) {
        atomic_store_explicit(&delayed_here, 0u, memory_order_relaxed);
    }
#endif
    threadgroup_barrier(mem_flags::mem_threadgroup);

    // The same for every thread of the threadgroup, so either all return
    // or none does. The dispatch has `max(1, blocks)` threadgroups, so
    // every block index below `blocks` is taken once.
    uint block = ticket;
    if (block >= p.blocks) {
        return;
    }
    uint start = block * p.block_size;
    uint n = min(p.block_size, p.count - start);

    // The block size is at most LB_MAX_ROUNDS * threads.
    uint rounds = min(div_ceil(n, threads), LB_MAX_ROUNDS);
    uint width = popcount(g.mask);
    uint below = (1u << lane) - 1u;
    ulong keys[LB_MAX_ROUNDS];
    uint ranks[LB_MAX_ROUNDS];

    // Each thread owns digits tid, tid + threads, ...: bit k of a mask
    // below is digit tid + k * threads.
    device atomic_uint *mine = status + (ulong(g.parity) * p.blocks + block) * RADIX;
    uint found = 0;
    uint mismatches = 0;
    uint insertions = 0;
#ifdef LB_TEST
    uint fault = faults[block];
    uint rereads = 0;
    uint exhausted = 0;
    uint waits = 0;
    bool delayed = false;
#endif
    uint first_state = block == 0 ? LB_INCLUSIVE : LB_AGGREGATE;

#if LB_ORDER != 0
    // Read the block's keys, in the positions the ranking takes them, and
    // count their digits.
    for (uint r = 0; r < rounds; ++r) {
        uint i = r * threads + simd * RANK_SIMD + lane;
        bool valid = i < n;
        keys[r] = valid ? src[start + i] : 0;
        uint d = uint((keys[r] >> g.shift) & ulong(g.mask));
        lb_add_digit(early, d, valid, lane);
    }
    threadgroup_barrier(mem_flags::mem_threadgroup);
#endif

#if LB_ORDER == 2
    // Post the block's counts before ranking: aggregates, or inclusive
    // values for block 0.
#ifdef LB_TEST
    if ((fault & LB_FAULT_DELAY) != 0 && lb_delay(counters, t.delay) != 0) {
        atomic_store_explicit(&delayed_here, 1u, memory_order_relaxed);
    }
#endif
    for (uint d = tid; d < RADIX; d += threads) {
#ifdef LB_TEST
        if ((fault & LB_FAULT_WITHHOLD) != 0 ||
            ((fault & LB_FAULT_DIGIT0_ONLY) != 0 && d != 0)) {
            continue;
        }
        if ((fault & LB_FAULT_DELAY_PARTIAL) != 0 && d != 0 && !delayed) {
            if (lb_delay(counters, t.delay) != 0) {
                atomic_store_explicit(&delayed_here, 1u, memory_order_relaxed);
            }
            delayed = true;
        }
#endif
        uint c = atomic_load_explicit(&early[d], memory_order_relaxed);
#ifdef LB_TEST
        if ((fault & LB_FAULT_POST_PLUS_ONE) != 0) {
            c += 1;
        }
#endif
        uint old = atomic_fetch_max_explicit(&mine[d], first_state | c, memory_order_relaxed);
        if (old != 0) {
            found = 1;
            if ((old & LB_COUNT_MASK) != c) {
                mismatches += 1;
            }
        }
    }
#endif

    // Ranking, as `sort_scatter_ranked`, keeping each key and its rank in
    // the block.
    for (uint r = 0; r < rounds; ++r) {
        threadgroup ushort *now = counts[r & 1u];
        threadgroup ushort *next = counts[(r & 1u) ^ 1u];
        uint i = r * threads + simd * RANK_SIMD + lane;
        bool valid = i < n;
#if LB_ORDER == 0
        ulong key = valid ? src[start + i] : 0;
#else
        ulong key = keys[r];
#endif
        uint d = uint((key >> g.shift) & ulong(g.mask));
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
        keys[r] = key;
        ranks[r] = uint(now[simd * RADIX + d]) + rank;
    }

#if LB_ORDER != 2
    // Post the block's counts: aggregates, or inclusive values for block 0.
#ifdef LB_TEST
    if ((fault & LB_FAULT_DELAY) != 0 && lb_delay(counters, t.delay) != 0) {
        atomic_store_explicit(&delayed_here, 1u, memory_order_relaxed);
    }
#endif
    for (uint d = tid; d < RADIX; d += threads) {
#ifdef LB_TEST
        if ((fault & LB_FAULT_WITHHOLD) != 0 ||
            ((fault & LB_FAULT_DIGIT0_ONLY) != 0 && d != 0)) {
            continue;
        }
        if ((fault & LB_FAULT_DELAY_PARTIAL) != 0 && d != 0 && !delayed) {
            if (lb_delay(counters, t.delay) != 0) {
                atomic_store_explicit(&delayed_here, 1u, memory_order_relaxed);
            }
            delayed = true;
        }
#endif
#if LB_ORDER == 0
        uint c = seen[d];
#else
        uint c = atomic_load_explicit(&early[d], memory_order_relaxed);
#endif
#ifdef LB_TEST
        if ((fault & LB_FAULT_POST_PLUS_ONE) != 0) {
            c += 1;
        }
#endif
        uint old = atomic_fetch_max_explicit(&mine[d], first_state | c, memory_order_relaxed);
        if (old != 0) {
            found = 1;
            if ((old & LB_COUNT_MASK) != c) {
                mismatches += 1;
            }
        }
    }
#endif

#ifdef LB_STAGE_KEYS
    // Staging, before the walk: each key is placed in threadgroup memory at
    // its local sorted position, its digit's first position within the
    // block plus its rank among the block's keys with that digit. `seen`
    // holds the block's count of each digit (complete after the ranking's
    // last barrier); the first positions are its exclusive prefix, within
    // each group of RANK_SIMD digits by one SIMD-group, then the totals of
    // the groups before it.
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
            if (slot < LB_STAGE_KEYS) {
                stage[slot] = keys[r];
            }
        }
    }
#endif

    // The look-back: `sum[k]` counts digit k's keys in the blocks visited.
    uint sum[LB_MAX_OWNED];
    uint owned = 0;
    for (uint k = 0; k < LB_MAX_OWNED; ++k) {
        sum[k] = 0;
        if (tid + k * threads < RADIX) {
            owned |= 1u << k;
        }
    }
    uint unresolved = block == 0 ? 0u : owned;
    for (uint step = 0; step < block; ++step) {
        uint j = block - 1 - step;
        uint slot = step % 3u;
        visits += 1;
        device atomic_uint *theirs = status + (ulong(g.parity) * p.blocks + j) * RADIX;
        if (tid == 0) {
            uint clear = (step + 1u) % 3u;
            for (uint f = 0; f < 3; ++f) {
                atomic_store_explicit(&flags[clear][f], 0u, memory_order_relaxed);
            }
        }
        uint stalled = 0;
        for (uint k = 0; k < LB_MAX_OWNED; ++k) {
            if ((unresolved & (1u << k)) == 0) {
                continue;
            }
            uint d = tid + k * threads;
            uint w = lb_read(&theirs[d]);
#ifdef LB_TEST
            if (lb_state(w) == 0) {
                waits += 1;
            }
#endif
            for (uint s = 0; s < LB_REREADS && lb_state(w) == 0; ++s) {
                w = lb_read(&theirs[d]);
#ifdef LB_TEST
                rereads += 1;
#endif
            }
            if (lb_state(w) == 0) {
                stalled |= 1u << k;
#ifdef LB_TEST
                exhausted += 1;
#endif
            } else {
                sum[k] += w & LB_COUNT_MASK;
                if (lb_state(w) == LB_INCLUSIVE || j == 0) {
                    unresolved &= ~(1u << k);
                }
            }
        }
        if (stalled != 0) {
            atomic_store_explicit(&flags[slot][0], 1u, memory_order_relaxed);
        }
        if (unresolved != 0 && j > 0) {
            atomic_store_explicit(&flags[slot][1], 1u, memory_order_relaxed);
        }
        threadgroup_barrier(mem_flags::mem_threadgroup);
        bool fall = atomic_load_explicit(&flags[slot][0], memory_order_relaxed) != 0;
        bool pending = atomic_load_explicit(&flags[slot][1], memory_order_relaxed) != 0;

        if (fall) {
            // Count block j's keys from the pass's input. j < block, so
            // block j is whole.
            if (tid == 0) {
                atomic_fetch_add_explicit(&counters[LB_STARTED], 1u, memory_order_relaxed);
            }
            uint jstart = j * p.block_size;
            uint jn = min(p.block_size, p.count - jstart);
            uint jrounds = div_ceil(jn, threads);
            for (uint r = 0; r < jrounds; ++r) {
                uint i = r * threads + tid;
                bool valid = i < jn;
                ulong key = valid ? src[jstart + i] : 0;
                uint d = uint((key >> g.shift) & ulong(g.mask));
                lb_add_digit(fallback, d, valid, lane);
            }
            threadgroup_barrier(mem_flags::mem_threadgroup);
            for (uint k = 0; k < LB_MAX_OWNED; ++k) {
                uint d = tid + k * threads;
                if (d >= RADIX) {
                    break;
                }
                uint c = atomic_exchange_explicit(&fallback[d], 0u, memory_order_relaxed);
                if ((stalled & (1u << k)) == 0) {
                    continue;
                }
                uint old = atomic_fetch_max_explicit(&theirs[d], LB_AGGREGATE | c,
                                                     memory_order_relaxed);
                if (old == 0) {
                    insertions += 1;
                } else if (lb_state(old) == LB_AGGREGATE && (old & LB_COUNT_MASK) != c) {
                    mismatches += 1;
                }
                if (lb_state(old) == LB_INCLUSIVE) {
                    sum[k] += old & LB_COUNT_MASK;
                    unresolved &= ~(1u << k);
                } else {
                    sum[k] += c;
                    if (j == 0) {
                        unresolved &= ~(1u << k);
                    }
                }
            }
            if (unresolved != 0 && j > 0) {
                atomic_store_explicit(&flags[slot][2], 1u, memory_order_relaxed);
            }
            threadgroup_barrier(mem_flags::mem_threadgroup);
            pending = atomic_load_explicit(&flags[slot][2], memory_order_relaxed) != 0;
            if (tid == 0) {
                atomic_fetch_add_explicit(&counters[LB_COMPLETED], 1u, memory_order_relaxed);
            }
        }
        if (!pending) {
            break;
        }
    }

    // Post the inclusive values, then turn `seen` into each digit's
    // output start for this block (staged: less the digit's first local
    // position, so that local position i of the digit's run goes to that
    // plus i; the sum wraps back into range).
    for (uint k = 0; k < LB_MAX_OWNED; ++k) {
        uint d = tid + k * threads;
        if (d >= RADIX) {
            break;
        }
        uint c = seen[d];
        bool post = block != 0;
#ifdef LB_TEST
        if ((fault & LB_FAULT_WITHHOLD) != 0 ||
            ((fault & LB_FAULT_DIGIT0_ONLY) != 0 && d != 0)) {
            post = false;
        }
        if (post && (fault & LB_FAULT_DELAY_PARTIAL) != 0 && d != 0 && !delayed) {
            if (lb_delay(counters, t.delay) != 0) {
                atomic_store_explicit(&delayed_here, 1u, memory_order_relaxed);
            }
            delayed = true;
        }
#endif
        if (post) {
            uint word = LB_INCLUSIVE | (sum[k] + c);
            uint old = atomic_fetch_max_explicit(&mine[d], word, memory_order_relaxed);
            // Only the block itself writes an inclusive word to its own
            // words, so this counts only a defect; no test fault reaches
            // it.
            if (lb_state(old) == LB_INCLUSIVE && old != word) {
                mismatches += 1;
            }
        }
#ifdef LB_STAGE_KEYS
        seen[d] = starts[g.pass * RADIX + d] + sum[k] - first[d];
#else
        seen[d] = starts[g.pass * RADIX + d] + sum[k];
#endif
    }

    // Zero this block's words of the other array, which the next pass
    // uses and no block of this pass reads.
    device atomic_uint *other = status + (ulong(g.parity ^ 1u) * p.blocks + block) * RADIX;
    for (uint d = tid; d < RADIX; d += threads) {
        atomic_store_explicit(&other[d], 0u, memory_order_relaxed);
    }

    if (found != 0) {
        atomic_store_explicit(&tally[0], 1u, memory_order_relaxed);
    }
    if (mismatches != 0) {
        atomic_fetch_add_explicit(&tally[1], mismatches, memory_order_relaxed);
    }
    if (insertions != 0) {
        atomic_fetch_add_explicit(&tally[2], insertions, memory_order_relaxed);
    }
#ifdef LB_TEST
    if (rereads != 0) {
        atomic_fetch_add_explicit(&tally[3], rereads, memory_order_relaxed);
    }
    if (exhausted != 0) {
        atomic_fetch_add_explicit(&tally[4], exhausted, memory_order_relaxed);
    }
    if (waits != 0) {
        atomic_fetch_add_explicit(&tally[5], waits, memory_order_relaxed);
    }
#endif
    threadgroup_barrier(mem_flags::mem_threadgroup);

    // A position at or past `count`, which a correct pass never computes,
    // is not written.
#ifdef LB_STAGE_KEYS
    // Thread `tid` writes local positions tid, tid + threads, ...; local
    // position `i` holds the block's key of sorted rank `i`. The order is
    // stable: local positions order the block's keys by digit and, within
    // a digit, by their stable rank (input order), and each digit's run
    // keeps that order on its way to the digit's output start, so every
    // key reaches the position the unstaged write gives it.
    for (uint r = 0; r < rounds; ++r) {
        uint i = r * threads + tid;
        if (i < n) {
            ulong key = stage[i];
            uint d = uint((key >> g.shift) & ulong(g.mask));
            uint position = seen[d] + i;
            if (position < p.count) {
                dst[position] = key;
            }
        }
    }
#else
    for (uint r = 0; r < rounds; ++r) {
        uint i = r * threads + simd * RANK_SIMD + lane;
        if (i < n) {
            uint d = uint((keys[r] >> g.shift) & ulong(g.mask));
            uint position = seen[d] + ranks[r];
            if (position < p.count) {
                dst[position] = keys[r];
            }
        }
    }
#endif

    // The diagnostic counters, outside LB_TEST as well: one add per
    // nonzero counter per block-pass, all blocks adding to the same words.
    // They cost time, and not in one direction. Built without these adds,
    // the fallback adds and the tallies above, the default order's sort
    // of 2^20 to 2^24 keys took 0.77 to 0.80 of the time at blocks of 256
    // and 1.09 to 1.26 at blocks of 2048; count, post, rank staged took
    // 0.89 to 0.91 at 256 and 0.96 to 1.02 at 2048
    // (`spinext/reports/sort.md`, "After the review"). The measured kernel
    // keeps them.
    if (tid == 0) {
        if (visits != 0) {
            atomic_fetch_add_explicit(&counters[LB_VISITS], visits, memory_order_relaxed);
        }
        if (atomic_load_explicit(&tally[0], memory_order_relaxed) != 0) {
            atomic_fetch_add_explicit(&counters[LB_FOUND], 1u, memory_order_relaxed);
        }
        const uint words[5] = {LB_MISMATCHES, LB_INSERTIONS, LB_REREAD_COUNT, LB_EXHAUSTED,
                               LB_WAITS};
        for (uint w = 0; w < 5; ++w) {
            uint v = atomic_load_explicit(&tally[w + 1], memory_order_relaxed);
            if (v != 0) {
                atomic_fetch_add_explicit(&counters[words[w]], v, memory_order_relaxed);
            }
        }
#ifdef LB_TEST
        if (atomic_load_explicit(&delayed_here, memory_order_relaxed) != 0) {
            atomic_fetch_add_explicit(&counters[LB_DELAYS], 1u, memory_order_relaxed);
        }
#endif
    }
}
