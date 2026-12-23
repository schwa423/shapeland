// No input of the test reaches a call of wide_divide.
#if defined(__METAL_VERSION__)
#include <metal_stdlib>
using namespace metal;
#endif
#if defined(INLINED)
#define CALLED __attribute__((always_inline)) static
#else
#define CALLED __attribute__((noinline)) static
#endif
constant uint EVEN_ODD = 1u;
constant uint CELLS = 256u;
constant uint MAX_LINES = 4096u;
struct Shape {
    int tx0;
    int ty0;
    uint w;
    uint h;
    uint tile_base;
    uint row_base;
    uint rule;
    uint reserved0;
};
struct Params {
    uint segments;
    uint shapes;
    uint tiles;
    uint rows;
    uint line_count;
    uint max_w;
    uint max_h;
    uint tile_base;
    uint first_out;
    uint end_out;
    uint page;
    uint reserved1;
};
static inline uint shade(uint v, uint rule) {
    uint a = v & 0xffffffu;
    a = min(a, 2048u) + rule;
    return a >> 4u;
}
CALLED uint wide_divide(uint hi, uint lo, uint d, thread uint& rem) {
    uint n = (hi << 11u) | (lo >> 21u);
    uint q = n / d;
    uint a = 0u;
    n = ((n - a * d) << 10u) | (lo & 1023u);
    a = n / d;
    rem = n - a * d;
    return (q << 10u) | a;
}
static inline int offset(uint m, uint t, uint dy, bool negative) {
    uint lo = m * t;
    uint hi = mulhi(m, t);
    uint q;
    uint rem;
    if (hi == 0u) {
        q = lo / dy;
        rem = 0u;
    } else {
        q = wide_divide(hi, lo, dy, rem);
    }
    int v = int(q + rem);
    return negative ? -v : v;
}
struct Band {
    uint h;
    int l;
    int r;
    uint w;
    uint reciprocal;
};
static inline uint area(Band b, int c) {
    if (c <= b.l) {
        return 0u;
    }
    if (c >= b.r) {
        return b.h * b.w + 2u * b.h * uint(c - b.r);
    }
    uint d = uint(c - b.l);
    uint n = b.h * d;
    if (b.w < 8192u) {
        n *= d;
        uint e = mulhi(n, b.reciprocal);
        return e;
    }
    uint rem;
    return wide_divide(mulhi(n, d), n * d, b.w, rem);
}
static inline void add_line(int4 s, int xl, int yt, thread uint* value) {
    bool down = s.w > s.y;
    int x0 = down ? s.x : s.z;
    int y0 = down ? s.y : s.w;
    int x1 = down ? s.z : s.x;
    int y1 = down ? s.w : s.y;
    int ya = max(y0, yt);
    int yb = min(y1, yt + 32);
    if (ya >= yb) {
        return;
    }
    uint dy = uint(y1 - y0);
    bool negative = x1 < x0;
    uint m = negative ? uint(x0 - x1) : uint(x1 - x0);
    int xa = ya == y0 ? x0 : x0 + offset(m, uint(ya - y0), dy, negative);
    int xb = yb == y1 ? x1 : x0 + offset(m, uint(yb - y0), dy, negative);
    Band b;
    b.h = uint(yb - ya);
    b.l = min(xa, xb);
    b.r = max(xa, xb);
    if (b.l >= xl + 128) {
        return;
    }
    b.w = uint(b.r - b.l);
    b.reciprocal = 0xffffffffu / max(b.w, 1u);
    uint before = area(b, xl);
    for (uint i = 0u; i < 4u; ++i) {
        uint k = area(b, xl + 32 * int(i) + 32);
        uint t = k - before;
        before = k;
        value[i] += down ? t : 0u - t;
    }
}
#if defined(__METAL_VERSION__)
kernel void test(device const Shape* shapes [[buffer(0)]],
                     constant Params& p [[buffer(1)]],
                     device const uint* counts [[buffer(2)]],
                     device const uint* offsets [[buffer(3)]],
                     device const int4* lines [[buffer(5)]],
                     device uint* bytes [[buffer(7)]],
                     uint group [[threadgroup_position_in_grid]],
                     uint lid [[thread_position_in_threadgroup]]) {
    uint out_tile = p.first_out + group;
    if (group >= p.tiles || out_tile >= p.end_out) {
        return;
    }
    uint tile = group;
    uint shape = min(group, p.shapes - 1u);
    Shape f = shapes[shape];
    uint n = counts[tile];
    if (n > MAX_LINES) {
        n = MAX_LINES;
    }
    uint first = min(offsets[tile], p.line_count);
    n = min(n, p.line_count - first);
    uint row = lid >> 2u;
    uint column = (lid & 3u) * 4u;
    int xl = 512 * f.tx0 + 32 * int(column);
    int yt = 512 * f.ty0 + 32 * int(row);
    int c = int(row);
    uint value[4];
    for (uint i = 0u; i < 4u; ++i) {
        value[i] = 64u * uint(c);
    }
    for (uint r = 0u; r < n; ++r) {
        add_line(lines[first + r], xl, yt, value);
    }
    uint word = 0u;
    for (uint i = 0u; i < 4u; ++i) {
        word ^= shade(value[i], f.rule) << (8u * i);
    }
    bytes[out_tile * (CELLS / 4u) + lid] = word;
}
#endif
