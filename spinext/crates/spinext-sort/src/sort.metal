// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The first version's kernels (design/004, "Algorithm"): for the indirect
// form a one-thread setup that reads the count, then per pass a count, a
// scan in four dispatches, and a scatter. One thread owns one block of
// keys and processes them in input order, so no kernel needs atomics or
// threadgroup memory, and no thread waits on another.
//
// The table has one row of 256 counts per block: entry `block * 256 +
// digit`. Every loop runs a number of times fixed before it starts: 256,
// a block's key count, SCAN_CHUNK, or a chunk count. The setup kernel has
// no loop.
//
// `src/metal.rs` prepends `#define SCAN_CHUNK <rows>u` to this source.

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
    uint chunks;     // ceil(blocks / SCAN_CHUNK)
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

// The control buffer `sort_setup` writes, in 32-bit words: the `Sizes`,
// then two `MTLDispatchThreadgroupsIndirectArguments` (three threadgroup
// counts each): one thread per block, and one thread per table column of
// each scan chunk. Matches the `CONTROL_*` constants in `src/metal.rs`.
#define CONTROL_BLOCK_GROUPS 4u
#define CONTROL_CHUNK_GROUPS 7u

// ceil(n / d) for d > 0, without forming n + d - 1, which can overflow.
static uint div_ceil(uint n, uint d) {
    return n / d + (n % d != 0 ? 1u : 0u);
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
    uint chunks = div_ceil(blocks, SCAN_CHUNK);
    control[0] = n;
    control[1] = p.block_size;
    control[2] = blocks;
    control[3] = chunks;
    control[CONTROL_BLOCK_GROUPS] = max(1u, div_ceil(blocks, p.group_width));
    control[CONTROL_BLOCK_GROUPS + 1] = 1;
    control[CONTROL_BLOCK_GROUPS + 2] = 1;
    // chunks <= 2^20, so chunks * RADIX <= 2^28.
    control[CONTROL_CHUNK_GROUPS] = max(1u, div_ceil(chunks * RADIX, p.group_width));
    control[CONTROL_CHUNK_GROUPS + 1] = 1;
    control[CONTROL_CHUNK_GROUPS + 2] = 1;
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

// Scan, dispatch 1 of 4: thread `chunk * 256 + d` sums column `d` over
// the chunk's rows into `chunk_totals`.
kernel void sort_scan_reduce(device const uint *table [[buffer(0)]],
                             device uint *chunk_totals [[buffer(1)]],
                             constant Sizes &p [[buffer(2)]],
                             uint id [[thread_position_in_grid]]) {
    uint chunk = id / RADIX;
    uint d = id % RADIX;
    if (chunk >= p.chunks) {
        return;
    }
    uint first = chunk * SCAN_CHUNK;
    uint rows = min(SCAN_CHUNK, p.blocks - first);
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
    uint first = chunk * SCAN_CHUNK;
    uint rows = min(SCAN_CHUNK, p.blocks - first);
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
