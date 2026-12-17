// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The block scan of the place and rasterize kernels: the exclusive prefix
// sum of `len` words, a reduce-then-scan over blocks of SCAN_BLOCK words
// in three dispatches. `spinext_metal::msl::with_scan()` puts this source
// after the generated header and before each library's kernels, preceded
// by the definition of SCAN_THREADS, the threads per threadgroup of that
// library's kernels (PLACE_THREADS or RASTER_THREADS), so that the size
// is fixed when the library compiles. Each library's three scan kernels
// bind their own buffers, read the length, store the total and call the
// functions below:
//
// - `scan_reduce()`: one threadgroup per block, the sum of its values;
// - `scan_sums()`: one threadgroup turns the blocks' sums, in place, into
//   each block's exclusive start, SCAN_BLOCK sums per chunk, and returns
//   the total;
// - `scan_blocks()`: one threadgroup per block writes each value's
//   exclusive position, its block's start plus the values before it in
//   the block.
//
// Each takes `tmp`, SCAN_THREADS words of threadgroup memory (1 KB at
// 256 threads) that the kernel declares, as MSL allows threadgroup arrays
// only in a kernel's scope. Every loop's bound is fixed before the loop
// starts: log2(SCAN_THREADS) steps (8 at 256), SCAN_PER_THREAD values per
// thread, and `scan_sums()`' chunk count.

// Values per scan block.
constant uint SCAN_BLOCK = SCAN_THREADS * SCAN_PER_THREAD;

// The exclusive prefix sum of one value per thread across the threadgroup
// (Hillis and Steele, log2(SCAN_THREADS) steps over SCAN_THREADS words of
// `tmp`); sets `total` to the sum of every thread's value.
static inline uint group_exclusive(uint v, uint lid, threadgroup uint* tmp, thread uint& total) {
    tmp[lid] = v;
    threadgroup_barrier(mem_flags::mem_threadgroup);
    for (uint off = 1u; off < SCAN_THREADS; off <<= 1u) {
        uint add = lid >= off ? tmp[lid - off] : 0u;
        threadgroup_barrier(mem_flags::mem_threadgroup);
        tmp[lid] += add;
        threadgroup_barrier(mem_flags::mem_threadgroup);
    }
    uint inclusive = tmp[lid];
    total = tmp[SCAN_THREADS - 1u];
    threadgroup_barrier(mem_flags::mem_threadgroup);
    return inclusive - v;
}

// Reduce: the sum of the values of block `group` among the first `len` of
// `values`, returned to every thread of the threadgroup.
static inline uint scan_reduce(device const uint* values,
                               uint len,
                               uint group,
                               uint lid,
                               threadgroup uint* tmp) {
    uint at = group * SCAN_BLOCK + lid * SCAN_PER_THREAD;
    uint v = 0u;
    for (uint q = 0u; q < SCAN_PER_THREAD; ++q) {
        if (at + q < len) {
            v += values[at + q];
        }
    }
    uint total;
    group_exclusive(v, lid, tmp, total);
    return total;
}

// Scan of the reductions: turns the `blocks` sums of `sums`, in place, into
// each block's exclusive start, SCAN_BLOCK sums per chunk, and returns the
// total to every thread of the threadgroup.
static inline uint scan_sums(device uint* sums, uint blocks, uint lid, threadgroup uint* tmp) {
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
    return carry;
}

// Scan within blocks: writes the exclusive position of each value of block
// `group` among the first `len` of `values` to `positions`, the block's
// start in `starts` plus the values before it in the block.
static inline void scan_blocks(device const uint* values,
                               uint len,
                               device const uint* starts,
                               device uint* positions,
                               uint group,
                               uint lid,
                               threadgroup uint* tmp) {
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
