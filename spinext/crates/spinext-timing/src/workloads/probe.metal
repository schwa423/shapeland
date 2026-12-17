// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The harness's GPU calibration probe (design/009, "Terms"): one dispatch
// of known work, timed by its command buffer. Each thread runs a chain of
// PROBE_ITERATIONS dependent integer steps and writes its result once.
//
// Bounds (D-21): the loop count is PROBE_ITERATIONS, a compile-time
// constant; the only index is the thread's position in the grid, checked
// below PROBE_THREADS, a constant of this file, and the harness allocates
// `out` at exactly PROBE_THREADS words (gpu_probe.rs); the kernel reads no
// buffer, so no length, count or index comes from one. The dispatch sizes
// are a fixed set chosen on the CPU (gpu_probe.rs, WorkFactor), each at
// most PROBE_THREADS.

#include <metal_stdlib>
using namespace metal;

constant uint PROBE_ITERATIONS = 2048;
constant uint PROBE_THREADS = 262144;

kernel void spinext_timing_probe(device uint *out [[buffer(0)]],
                                 uint gid [[thread_position_in_grid]]) {
    if (gid >= PROBE_THREADS) {
        return;
    }
    uint x = gid;
    for (uint i = 0; i < PROBE_ITERATIONS; ++i) {
        x = (x * 1664525u + 1013904223u) ^ (x >> 13);
    }
    out[gid] = x;
}
