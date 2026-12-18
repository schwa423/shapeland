// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Experiment x12b (design/012, "The experiment before the build", part
// (b); D-56, D-57): the second preparation's per-point transform in exact
// integers, and a float kernel doing the same job as a speed reference.
// Compiled only by the experiment (`xform_hooks.rs`), never at a
// renderer's start.
//
// Bounds (D-21): `params` holds the point count and the fill count, both
// written by the CPU; the CPU sizes `points`, `fill_of` and `out` for the
// point count and the table for the fill count (8 words a fill). The
// thread index is checked below the point count; the fill index is
// clamped to the fill count less one; the shift k is clamped to 35..39.
// No loop. Each thread writes only `out[gid]`.

// Per fill, 8 longs: A00, A01, A10, A11, C_x, C_y, k, unused.
constant uint XFORM_INT_WORDS = 8;
// Per fill, 8 floats: m00, m01, m10, m11, c_x, c_y, unused, unused.
constant uint XFORM_FLOAT_WORDS = 8;

// The integer rule: S_x = (A00*q_x + A01*q_y) + C_x and
// X = (S_x + 2^(k-1)) >> k (arithmetic), likewise Y, in signed 64-bit
// integers; X and Y written as signed 32-bit integers.
kernel void xform_int(constant uint *params [[buffer(0)]],
                      device const int2 *points [[buffer(1)]],
                      device const uint *fill_of [[buffer(2)]],
                      device const long *table [[buffer(3)]],
                      device int2 *out [[buffer(4)]],
                      uint gid [[thread_position_in_grid]]) {
    uint n = params[0];
    uint fills = params[1];
    if (gid >= n) {
        return;
    }
    uint f = min(fill_of[gid], max(fills, 1u) - 1u);
    device const long *t = table + XFORM_INT_WORDS * f;
    long k = clamp(t[6], long(35), long(39));
    int2 q = points[gid];
    long qx = long(q.x);
    long qy = long(q.y);
    long sx = (t[0] * qx + t[1] * qy) + t[4];
    long sy = (t[2] * qx + t[3] * qy) + t[5];
    long half = long(1) << (k - 1);
    out[gid] = int2(int((sx + half) >> k), int((sy + half) >> k));
}

// The float reference: two multiply-adds per coordinate on stored points
// as floats, rounded to the nearest integer, ties to even (`rint`).
kernel void xform_float(constant uint *params [[buffer(0)]],
                        device const float2 *points [[buffer(1)]],
                        device const uint *fill_of [[buffer(2)]],
                        device const float *table [[buffer(3)]],
                        device int2 *out [[buffer(4)]],
                        uint gid [[thread_position_in_grid]]) {
    uint n = params[0];
    uint fills = params[1];
    if (gid >= n) {
        return;
    }
    uint f = min(fill_of[gid], max(fills, 1u) - 1u);
    device const float *t = table + XFORM_FLOAT_WORDS * f;
    float2 p = points[gid];
    float x = fma(t[0], p.x, fma(t[1], p.y, t[4]));
    float y = fma(t[2], p.x, fma(t[3], p.y, t[5]));
    out[gid] = int2(int(rint(x)), int(rint(y)));
}
