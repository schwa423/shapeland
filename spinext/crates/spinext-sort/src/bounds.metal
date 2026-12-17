// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The bound kernels of design/004's measurement: reading every key,
// copying every key, and writing every key to a destination computed from
// its index. They move the bytes the sort moves without its counting and
// ranking, so their rates on the same machine bound the sort's.
//
// No kernel uses atomics, and every loop runs a number of times fixed
// before it starts: READ_ITEMS, or a block's key count.
//
// `src/metal/testing/bounds.rs` prepends `#define READ_ITEMS <keys>u` to
// this source.

#include <metal_stdlib>
using namespace metal;

#define STREAMS 256u

// Matches `BoundParams` in `src/metal/testing/bounds.rs`.
struct BoundParams {
    uint count;      // keys, at most 2^28
    uint block_size; // keys per block, for `bound_copy_blocked` and the
                     // shuffled pattern (a power of two for the latter)
    uint pattern;    // the scatter's destinations: 0 identity, 1 shuffled
                     // within a block, 2 STREAMS interleaved streams
    uint threads;    // threads of `bound_read` with work: ceil(count /
                     // READ_ITEMS)
};

// Read: thread `t` of `p.threads` reads the keys `t + k * p.threads`, for
// k below READ_ITEMS, that lie below the count, so that each load of a
// SIMD-group is of consecutive keys. Each SIMD-group writes the XOR of
// its threads' keys to `out[simd group]`, so that no load can be left
// out.
kernel void bound_read(device const ulong *keys [[buffer(0)]],
                       device ulong *out [[buffer(1)]],
                       constant BoundParams &p [[buffer(2)]],
                       uint t [[thread_position_in_grid]],
                       uint lane [[thread_index_in_simdgroup]],
                       uint simd_width [[threads_per_simdgroup]]) {
    ulong x = 0;
    if (t < p.threads) {
        for (uint k = 0; k < READ_ITEMS; ++k) {
            ulong i = ulong(t) + ulong(k) * p.threads;
            if (i < p.count) {
                x ^= keys[i];
            }
        }
    }
    uint2 halves = as_type<uint2>(x);
    halves = uint2(simd_xor(halves.x), simd_xor(halves.y));
    // Every thread of the grid reaches the SIMD-group function above; the
    // grid is a whole number of threadgroups, each of whole SIMD-groups.
    uint group = t / simd_width;
    if (lane == 0 && group * simd_width < p.threads) {
        out[group] = as_type<ulong>(halves);
    }
}

// Copy: thread `i` copies key `i`.
kernel void bound_copy(device const ulong *src [[buffer(0)]],
                       device ulong *dst [[buffer(1)]],
                       constant BoundParams &p [[buffer(2)]],
                       uint i [[thread_position_in_grid]]) {
    if (i < p.count) {
        dst[i] = src[i];
    }
}

// Copy with the sort's threads: thread `block` copies its block's keys in
// order, as the sort's count and scatter kernels read them.
kernel void bound_copy_blocked(device const ulong *src [[buffer(0)]],
                               device ulong *dst [[buffer(1)]],
                               constant BoundParams &p [[buffer(2)]],
                               uint block [[thread_position_in_grid]]) {
    uint blocks = p.count / p.block_size + (p.count % p.block_size != 0 ? 1u : 0u);
    if (block >= blocks) {
        return;
    }
    // block < blocks, so start < count and the product does not overflow.
    uint start = block * p.block_size;
    uint n = min(p.block_size, p.count - start);
    for (uint i = 0; i < n; ++i) {
        dst[start + i] = src[start + i];
    }
}

// The destination of key `i` of `count` under `pattern`. Each pattern is
// a permutation of 0 to count - 1. Matches `destination` in
// `src/metal/testing/bounds.rs`.
static uint destination(uint i, uint count, uint block_size, uint pattern) {
    if (pattern == 1u) {
        // Within each whole block, index j goes to (j * 167 + 89) mod
        // block_size, a permutation when block_size is a power of two. A
        // partial last block keeps its order.
        uint start = i & ~(block_size - 1u);
        if (count - start < block_size) {
            return i;
        }
        uint j = i - start;
        return start + ((j * 167u + 89u) & (block_size - 1u));
    }
    if (pattern == 2u) {
        // Key i goes to stream i mod STREAMS, after the keys of that
        // stream before it. Stream s holds q + (s < r ? 1 : 0) keys,
        // with q = count / STREAMS and r = count % STREAMS, and starts
        // after the streams before it.
        uint q = count / STREAMS;
        uint r = count % STREAMS;
        uint s = i % STREAMS;
        return s * q + min(s, r) + i / STREAMS;
    }
    return i;
}

// Scatter: thread `i` writes key `i` to its destination.
kernel void bound_scatter(device const ulong *src [[buffer(0)]],
                          device ulong *dst [[buffer(1)]],
                          constant BoundParams &p [[buffer(2)]],
                          uint i [[thread_position_in_grid]]) {
    if (i < p.count) {
        dst[destination(i, p.count, p.block_size, p.pattern)] = src[i];
    }
}

// The staged pattern: the keys of each whole block of `p.block_size` keys
// (a multiple of STREAMS) form STREAMS runs of `p.block_size / STREAMS`
// consecutive local positions, run `s` going to stream `s` after the runs
// of the same stream from earlier blocks; a partial last block keeps its
// place. Thread `i` writes key `i`, so consecutive lanes write consecutive
// addresses within a run: the pattern a scatter that stages its block in
// local sorted order writes when every digit holds the same number of a
// block's keys. Matches `staged_destination` in
// `src/metal/testing/bounds.rs`.
kernel void bound_scatter_staged(device const ulong *src [[buffer(0)]],
                                 device ulong *dst [[buffer(1)]],
                                 constant BoundParams &p [[buffer(2)]],
                                 uint i [[thread_position_in_grid]]) {
    if (i >= p.count) {
        return;
    }
    uint whole = p.count / p.block_size;
    uint block = i / p.block_size;
    uint destination = i;
    if (block < whole) {
        uint run = p.block_size / STREAMS;
        uint local = i - block * p.block_size;
        uint s = local / run;
        destination = s * whole * run + block * run + (local - s * run);
    }
    dst[destination] = src[i];
}
