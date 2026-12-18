// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The window's present P1 (design/009, "The window"): one triangle that
// covers the drawable; each fragment reads its pixel from the renderer's
// target buffer (W x H RGBA8 words, row by row) and writes it to the
// layer's BGRA8Unorm drawable. The fragment returns the pixel's red,
// green, blue and alpha as they are; the attachment's BGRA8 layout
// stores them with red and blue swapped in memory, which is the swap.
//
// Bounds (D-21): the vertex index is clamped below 3, the size of the
// constant array it indexes. The fragment's index is computed from its
// position alone: x and y are clamped below the width and height of
// `size`, a uniform buffer the harness writes on the CPU, and the index
// y * width + x is clamped below width * height. The harness asserts
// width and height are at least 1, at most 16384, and that the target
// buffer is at least 4 * width * height bytes long before binding it
// (present.rs). Nothing read from the target buffer is used as an index
// or a length. No loop.

#include <metal_stdlib>
using namespace metal;

struct PresentSize {
    uint width;
    uint height;
};

struct PresentVertex {
    float4 position [[position]];
};

constant float2 PRESENT_CORNERS[3] = {
    float2(-1.0, -1.0),
    float2(3.0, -1.0),
    float2(-1.0, 3.0),
};

vertex PresentVertex spinext_timing_present_vertex(uint vid [[vertex_id]]) {
    PresentVertex out;
    out.position = float4(PRESENT_CORNERS[min(vid, 2u)], 0.0, 1.0);
    return out;
}

fragment float4 spinext_timing_present_fragment(
    PresentVertex in [[stage_in]],
    device const uint *pixels [[buffer(0)]],
    constant PresentSize &size [[buffer(1)]]) {
    uint width = max(size.width, 1u);
    uint height = max(size.height, 1u);
    uint x = min(uint(max(in.position.x, 0.0)), width - 1u);
    uint y = min(uint(max(in.position.y, 0.0)), height - 1u);
    uint index = min(y * width + x, width * height - 1u);
    return unpack_unorm4x8_to_float(pixels[index]);
}
