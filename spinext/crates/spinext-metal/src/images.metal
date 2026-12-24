// <images>
// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The kernels and functions of images (design/024): one image block, so
// that a source without its blocks holds none of it. The structs are those
// that `spinext_metal::msl::image_declarations()` declares before it.
//
// No loop but image_copy's binary search, of at most 32 steps. Every index
// is clamped to, or tested against, a count the CPU wrote, at the same
// place as in the model (`spinext_metal::model::image`).

// The buffer of the rows: an ImageHead, its image rows, its paint rows.
// Paint `index`, clamped to the last.
static inline PaintRow paint_row(device const ImageHead* head, uint index) {
    device const ImageRow* images = (device const ImageRow*)(head + 1);
    device const PaintRow* paints = (device const PaintRow*)(images + head->images);
    return paints[min(index, head->paints - 1u)];
}

// The texels of the source rectangle read on one axis, and the weight of
// the second.
struct PaintAxis {
    uint first;
    uint second;
    uint weight;
};

// R50 on one axis, at surface coordinate `at` for the origin `origin` and
// the source's texels `first` to `end`, enlarged by S = 2^m, m at most 8:
// n = 2·(at − origin) + 1 − S, i = ⌊n / 2S⌋ (an arithmetic shift) and the
// weight n mod 2S (a mask), both exact for a negative n.
static inline PaintAxis paint_axis(int at, uint origin, uint first, uint end, uint m) {
    uint s = 1u << m;
    uint n = (uint(at) - origin) * 2u + 1u - s;
    int i = int(n) >> int(m + 1u);
    // The clamp into the source rectangle.
    uint last = end > first ? end - first - 1u : 0u;
    PaintAxis a;
    a.first = first + min(uint(max(i, 0)), last);
    a.second = first + min(uint(max(i + 1, 0)), last);
    a.weight = n & (2u * s - 1u);
    return a;
}

// The four channels of texel (u, v) of `image`; a coverage texel's value in
// each. The word is clamped to the image's words, then to the pool's.
static inline uint4 paint_texel(device const uint* pool,
                                uint pool_words,
                                ImageRow image,
                                bool coverage,
                                uint u,
                                uint v) {
    uint offset = v * image.stride + (coverage ? u >> 2u : u);
    offset = min(offset, max(image.words, 1u) - 1u);
    uint last = pool_words - 1u;
    uint base = min(image.base, last);
    uint word = pool[base + min(offset, last - base)];
    return coverage ? uint4((word >> (8u * (u & 3u))) & 0xffu) : uint4(as_type<uchar4>(word));
}

// R50: the value of paint `p` at surface pixel (x, y), after alpha 255 for an
// opaque paint and the clamp to alpha; a coverage image's in each channel.
static inline uint4 paint_value(device const ImageHead* head,
                                device const uint* pool,
                                PaintRow p,
                                int x,
                                int y) {
    device const ImageRow* images = (device const ImageRow*)(head + 1);
    ImageRow image = images[min(p.image, head->images - 1u)];
    uint pool_words = head->pool_words;
    bool coverage = (p.form & PAINT_COVERAGE) != 0u;
    uint m = min(p.form & 15u, 8u);
    PaintAxis u = paint_axis(x, p.ax, p.first & 0xffffu, p.end & 0xffffu, m);
    PaintAxis v = paint_axis(y, p.ay, p.first >> 16u, p.end >> 16u, m);
    uint4 value = paint_texel(pool, pool_words, image, coverage, u.first, v.first);
    if (m != 0u) {
        // The weights sum to 4S², at most 2^18, so a sum is below 2^26.
        uint two = 2u << m;
        value *= (two - u.weight) * (two - v.weight);
        value += paint_texel(pool, pool_words, image, coverage, u.second, v.first) *
                 (u.weight * (two - v.weight));
        value += paint_texel(pool, pool_words, image, coverage, u.first, v.second) *
                 ((two - u.weight) * v.weight);
        value += paint_texel(pool, pool_words, image, coverage, u.second, v.second) *
                 (u.weight * v.weight);
        value = (value + (2u << (2u * m))) >> (2u * m + 2u);
    }
    if (!coverage) {
        // An opaque paint's alpha first, then the clamp to it.
        if ((p.form & PAINT_OPAQUE) != 0u) {
            value.a = 255u;
        }
        value = min(value, uint4(value.a));
    }
    return value;
}

// The uploads of a command buffer: one thread per staged word, which writes
// its value to its destination. No two staged words have the same one. A
// destination outside the pool is not written.
kernel void image_upload(device const UploadWord* staged [[buffer(0)]],
                         constant UploadParams& p [[buffer(1)]],
                         device uint* pool [[buffer(2)]],
                         uint gid [[thread_position_in_grid]]) {
    if (gid >= p.words) {
        return;
    }
    UploadWord w = staged[gid];
    if (w.at < p.pool_words) {
        pool[w.at] = w.value;
    }
}

// The copy of a growth: one thread per word of the live ranges. Word gid
// lies in the last row whose `first` is at most gid, found by a binary
// search, and is copied to the same word of the new pool; nothing is copied
// at or past the old pool's end, below which the new pool has every word.
kernel void image_copy(device const CopyRow* rows [[buffer(0)]],
                       constant CopyParams& p [[buffer(1)]],
                       device const uint* old_pool [[buffer(2)]],
                       device uint* new_pool [[buffer(3)]],
                       uint gid [[thread_position_in_grid]]) {
    if (gid >= p.words) {
        return;
    }
    // The rows whose `first` is at most gid.
    uint lo = 0u;
    uint hi = p.rows;
    for (uint step = 0u; step < 32u && lo < hi; ++step) {
        uint mid = lo + (hi - lo) / 2u;
        if (rows[mid].first <= gid) {
            lo = mid + 1u;
        } else {
            hi = mid;
        }
    }
    if (lo == 0u) {
        return;
    }
    CopyRow row = rows[lo - 1u];
    uint k = gid - row.first;
    if (row.base >= p.old_words || k >= p.old_words - row.base) {
        return;
    }
    new_pool[row.base + k] = old_pool[row.base + k];
}
// </images>
