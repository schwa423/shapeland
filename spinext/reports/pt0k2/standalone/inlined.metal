#if defined(__METAL_VERSION__)
#include <metal_stdlib>
using namespace metal;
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
    a = min(a, 2048u);
    return a >> 4u;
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
        return b.h * b.w;
    }
    uint d = uint(c - b.l);
    return mulhi(b.h * d * d, b.reciprocal);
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
    Band b;
    b.h = uint(yb - ya);
    b.l = min(x0, x1);
    b.r = max(x0, x1);
    b.w = uint(b.r - b.l);
    b.reciprocal = 0xffffffffu / max(b.w, 1u);
    for (uint i = 0u; i < 4u; ++i) {
        value[i] += area(b, xl + 32 * int(i) + 32);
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
