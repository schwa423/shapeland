// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The passes of effects (design/022, step e6). The structs are those that
// `gpu.rs` writes, all of four-byte fields. A pass is one dispatch of
// groups of 64 threads, each a tile of 8 x 8 of the cells one row of the
// pass's table writes, and one buffer holds the table: the head, the rows,
// then the weights or the strips.
//
// Every loop is bounded by a constant or by a count that the CPU wrote and
// a constant caps. Every index is tested against the plane it is in and
// against its buffer's length: a read outside is transparent and a write
// outside is not made.

constant uint EFFECT_SCRATCH = 1u;
constant uint EFFECT_MOST_REACH = 256u;
constant uint EFFECT_MOST_STRIPS = 65536u;

struct EffectHead {
    // The rows of the table.
    uint rows;
    // What follows the rows: the weights, or the strips.
    uint more;
    // 1 to blur along y, 0 along x.
    uint down;
    // The words of the images' buffer.
    uint image_words;
    // The texels of scratch.
    uint scratch_texels;
};

// Where the texels of a grid are: from texel (x, y) on, `width` by `height`.
struct EffectPlane {
    // EFFECT_SCRATCH, or 0 for a colour image.
    uint kind;
    // The first texel, and texels from a row to the next.
    uint base;
    uint stride;
    int x;
    int y;
    uint width;
    uint height;
};

// The cells a row writes.
struct EffectCells {
    // The first group, and the tiles side by side.
    uint first;
    uint across;
    uint width;
    uint height;
};

struct EffectRow {
    EffectCells cells;
    // The first cell on the grid of `to`.
    int x;
    int y;
    EffectPlane to;
    EffectPlane from;
};

// A shadow's image. Its cells are words of four texels. Lengths are pixels
// from the image's first corner.
struct EffectShadow {
    EffectCells cells;
    // The first word, words from a row to the next, texels in a row.
    uint base;
    uint stride;
    uint texels;
    // Its strips, the upper ones from the lowest up.
    uint first_strip;
    uint strips;
    // A texel's side, and 1 / (sqrt(2) sigma).
    float texel;
    float k;
    // The strips between the corners: their ends, and the first and the last
    // edge along y.
    float left;
    float right;
    float top;
    float bottom;
};

// `Strip` of coverage.rs.
struct EffectStrip {
    float left;
    float right;
    float top;
    float bottom;
    float height;
};

// The row whose groups hold `group`: the last whose first is not after it.
// At most 32 steps.
template <typename Row>
static inline uint effect_row(device const Row* rows, uint count, uint group) {
    uint low = 0u;
    uint high = count;
    for (uint i = 0u; i < 32u && high - low > 1u; i++) {
        uint middle = low + (high - low) / 2u;
        if (rows[middle].cells.first <= group) {
            low = middle;
        } else {
            high = middle;
        }
    }
    return low;
}

// The cell of a group's thread `member`; it may lie outside `cells`.
static inline uint2 effect_cell(EffectCells cells, uint group, uint member) {
    uint tile = group - cells.first;
    uint across = max(cells.across, 1u);
    return uint2(tile % across, tile / across) * 8u + uint2(member & 7u, (member >> 3u) & 7u);
}

// Where texel `at` of the grid is in the plane's buffer of `length` texels;
// `length` if it is in neither.
static inline uint effect_index(EffectPlane plane, int2 at, uint length) {
    // A place before the first texel wraps around and is past the last.
    uint2 p = uint2(at - int2(plane.x, plane.y));
    if (p.x >= plane.width || p.y >= plane.height) {
        return length;
    }
    return min(plane.base + p.y * plane.stride + p.x, length);
}

static inline float4 effect_load(device const uint* images,
                                 device const half4* scratch,
                                 device const EffectHead& head,
                                 EffectPlane plane,
                                 int2 at) {
    if (plane.kind == EFFECT_SCRATCH) {
        uint i = effect_index(plane, at, head.scratch_texels);
        return i < head.scratch_texels ? float4(scratch[i]) : float4(0.0f);
    }
    uint i = effect_index(plane, at, head.image_words);
    return i < head.image_words ? float4(as_type<uchar4>(images[i])) : float4(0.0f);
}

static inline void effect_store(device uint* images,
                                device half4* scratch,
                                device const EffectHead& head,
                                EffectPlane plane,
                                int2 at,
                                float4 value) {
    if (plane.kind == EFFECT_SCRATCH) {
        uint i = effect_index(plane, at, head.scratch_texels);
        if (i < head.scratch_texels) {
            scratch[i] = half4(value);
        }
        return;
    }
    uint i = effect_index(plane, at, head.image_words);
    if (i < head.image_words) {
        images[i] = as_type<uint>(uchar4(clamp(value + 0.5f, 0.0f, 255.0f)));
    }
}

// Each texel the mean of the four it covers.
kernel void effect_halve(device uint* images [[buffer(0)]],
                         device half4* scratch [[buffer(1)]],
                         device const EffectHead& head [[buffer(2)]],
                         uint group [[threadgroup_position_in_grid]],
                         uint member [[thread_index_in_threadgroup]]) {
    device const EffectRow* rows = (device const EffectRow*)(&head + 1);
    if (head.rows == 0u) {
        return;
    }
    EffectRow row = rows[effect_row(rows, head.rows, group)];
    uint2 cell = effect_cell(row.cells, group, member);
    if (cell.x >= row.cells.width || cell.y >= row.cells.height) {
        return;
    }
    int2 at = int2(row.x, row.y) + int2(cell);
    float4 sum = effect_load(images, scratch, head, row.from, 2 * at);
    sum += effect_load(images, scratch, head, row.from, 2 * at + int2(1, 0));
    sum += effect_load(images, scratch, head, row.from, 2 * at + int2(0, 1));
    sum += effect_load(images, scratch, head, row.from, 2 * at + int2(1, 1));
    effect_store(images, scratch, head, row.to, at, 0.25f * sum);
}

// Each texel the weighted sum of those up to `more` - 1 away on one axis.
// One weight and a reach of 0 make it a copy.
kernel void effect_blur(device uint* images [[buffer(0)]],
                        device half4* scratch [[buffer(1)]],
                        device const EffectHead& head [[buffer(2)]],
                        uint group [[threadgroup_position_in_grid]],
                        uint member [[thread_index_in_threadgroup]]) {
    device const EffectRow* rows = (device const EffectRow*)(&head + 1);
    device const float* weights = (device const float*)(rows + head.rows);
    if (head.rows == 0u || head.more == 0u) {
        return;
    }
    EffectRow row = rows[effect_row(rows, head.rows, group)];
    uint2 cell = effect_cell(row.cells, group, member);
    if (cell.x >= row.cells.width || cell.y >= row.cells.height) {
        return;
    }
    int2 at = int2(row.x, row.y) + int2(cell);
    int2 next = head.down != 0u ? int2(0, 1) : int2(1, 0);
    float4 sum = weights[0] * effect_load(images, scratch, head, row.from, at);
    uint reach = min(head.more - 1u, EFFECT_MOST_REACH);
    for (uint k = 1u; k <= reach; k++) {
        int2 by = next * int(k);
        float4 both = effect_load(images, scratch, head, row.from, at - by);
        both += effect_load(images, scratch, head, row.from, at + by);
        sum += weights[k] * both;
    }
    effect_store(images, scratch, head, row.to, at, sum);
}

// `erf` of coverage.rs. From 5 on it is 1 to a float's precision, and the
// powers of a larger x are too large for one.
static inline float effect_erf(float x) {
    float a = min(abs(x), 5.0f);
    float p = 0.0002765672f + a * 0.0000430638f;
    p = 0.0092705272f + a * (0.0001520143f + a * p);
    p = 1.0f + a * (0.0705230784f + a * (0.0422820123f + a * p));
    p *= p;
    p *= p;
    p *= p;
    p *= p;
    float e = 1.0f - 1.0f / p;
    return x < 0.0f ? -e : e;
}

// The Gaussian's integral from `from` to `to`, seen from `at`.
static inline float effect_between(float from, float to, float at, float k) {
    return 0.5f * (effect_erf((at - from) * k) - effect_erf((at - to) * k));
}

// The Gaussian at a distance.
static inline float effect_bell(float d, float k) {
    float z = d * k;
    return abs(z) > 4.0f ? 0.0f : 0.5641895835f * k * exp(-z * z);
}

// The closed form of coverage.rs, a word of four texels a thread.
kernel void effect_shadow(device uint* images [[buffer(0)]],
                          device const EffectHead& head [[buffer(2)]],
                          uint group [[threadgroup_position_in_grid]],
                          uint member [[thread_index_in_threadgroup]]) {
    device const EffectShadow* rows = (device const EffectShadow*)(&head + 1);
    device const EffectStrip* strips = (device const EffectStrip*)(rows + head.rows);
    if (head.rows == 0u) {
        return;
    }
    EffectShadow s = rows[effect_row(rows, head.rows, group)];
    uint2 cell = effect_cell(s.cells, group, member);
    if (cell.x >= s.cells.width || cell.y >= s.cells.height || cell.x >= s.stride) {
        return;
    }
    float4 x = (float4(cell.x * 4u) + float4(0.5f, 1.5f, 2.5f, 3.5f)) * s.texel;
    float y = (float(cell.y) + 0.5f) * s.texel;

    float down = effect_between(s.top, s.bottom, y, s.k);
    float4 sum;
    for (uint i = 0u; i < 4u; i++) {
        sum[i] = down * effect_between(s.left, s.right, x[i], s.k);
    }

    // The outline is the same upside down, and `up` is y in its upper half:
    // a strip of the lower half is no nearer than its upper one. The upper
    // ones' places fall from strip to strip, so those within 4 / k of `up`
    // follow each other.
    float up = min(y, s.top + s.bottom - y);
    float far = 4.0f / s.k;
    uint end = min(s.first_strip + min(s.strips, EFFECT_MOST_STRIPS), head.more);
    uint low = min(s.first_strip, end);
    uint high = end;
    for (uint i = 0u; i < 32u && low < high; i++) {
        uint middle = low + (high - low) / 2u;
        if (strips[middle].top > up + far) {
            low = middle + 1u;
        } else {
            high = middle;
        }
    }
    for (uint i = low; i < end; i++) {
        EffectStrip strip = strips[i];
        if (strip.top < up - far) {
            break;
        }
        float bells = effect_bell(y - strip.top, s.k) + effect_bell(y - strip.bottom, s.k);
        float factor = strip.height * bells;
        for (uint j = 0u; j < 4u; j++) {
            sum[j] += factor * effect_between(strip.left, strip.right, x[j], s.k);
        }
    }

    // The bytes past the row's last texel stay 0.
    uint4 bytes = uint4(clamp(255.0f * sum + 0.5f, 0.0f, 255.0f));
    uint word = 0u;
    for (uint i = 0u; i < 4u; i++) {
        if (cell.x * 4u + i < s.texels) {
            word |= bytes[i] << (8u * i);
        }
    }
    uint at = s.base + cell.y * s.stride + cell.x;
    if (at < head.image_words) {
        images[at] = word;
    }
}
