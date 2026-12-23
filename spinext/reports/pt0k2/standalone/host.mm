// host [DEFINE...]: compiles TEST_FILE (a .metal file named at build time), runs it
// twice in one command buffer over the same input buffers and into two ranges
// of one output buffer, 8 times, and prints how many 32-bit words differ
// between the two ranges and from the same functions run on the CPU.
// GROUPS (1 to 65536, default 6000) and SEED change the input.
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include <algorithm>
// The kernel's own functions, compiled for the CPU.
typedef uint32_t uint;
struct int4 { int x, y, z, w; };
static uint mulhi(uint a, uint b) { return (uint)(((uint64_t)a * b) >> 32); }
using std::max; using std::min;
#define thread
#define device
#define constant static const
#include TEST_FILE
#undef thread
#undef device
#undef constant
static uint32_t expected(const Shape &f, const int4 *lines, uint32_t n, uint32_t lid) {
  uint value[4];
  for (uint i = 0; i < 4; ++i) value[i] = 64u * (lid >> 2);
  for (uint r = 0; r < n; ++r) add_line(lines[r], 512 * f.tx0 + 128 * (int)(lid & 3), 512 * f.ty0 + 32 * (int)(lid >> 2), value);
  uint word = 0;
  for (uint i = 0; i < 4; ++i) word |= shade(value[i], f.rule) << (8 * i);
  return word;
}
static uint64_t state;
static uint32_t rnd(uint32_t n) { state = state * 6364136223846793005ull + 1442695040888963407ull; return (uint32_t)(state >> 33) % n; }
static uint32_t number(const char *name, uint32_t otherwise, uint32_t most) {
  const char *v = getenv(name);
  uint32_t n = v ? (uint32_t)strtoul(v, NULL, 10) : otherwise;
  return n < 1 ? 1 : n > most ? most : n;
}
int main(int argc, char **argv) {
  @autoreleasepool {
    id<MTLDevice> dev = MTLCreateSystemDefaultDevice();
    NSError *e = nil;
    MTLCompileOptions *o = [MTLCompileOptions new];
    NSMutableDictionary *m = [NSMutableDictionary new];
    for (int i = 1; i < argc; ++i) m[@(argv[i])] = @1;
    o.preprocessorMacros = m;
    NSString *text = [NSString stringWithContentsOfFile:@TEST_FILE encoding:NSUTF8StringEncoding error:&e];
    id<MTLLibrary> lib = text ? [dev newLibraryWithSource:text options:o error:&e] : nil;
    if (!lib) { NSLog(@"%@", e); return 2; }
    id<MTLComputePipelineState> p = [dev newComputePipelineStateWithFunction:[lib newFunctionWithName:@"test"] error:&e];
    if (!p || p.maxTotalThreadsPerThreadgroup < 64) { NSLog(@"%@", e); return 2; }
    uint32_t groups = number("GROUPS", 6000, 65536);
    state = number("SEED", 1, 1000000);
    const uint32_t most = 80;
    const int32_t origin = getenv("NEGATIVE") ? 40 : 0;
    id<MTLBuffer> shapes = [dev newBufferWithLength:32ul * groups options:0], counts = [dev newBufferWithLength:4ul * groups options:0];
    id<MTLBuffer> offsets = [dev newBufferWithLength:4ul * groups options:0];
    id<MTLBuffer> lines = [dev newBufferWithLength:16ul * groups * most options:0], out = [dev newBufferWithLength:512ul * groups options:0];
    uint32_t *f = (uint32_t *)shapes.contents, *n = (uint32_t *)counts.contents, *at = (uint32_t *)offsets.contents, total = 0;
    int32_t *l = (int32_t *)lines.contents;
    for (uint32_t g = 0; g < groups; ++g, f += 8) {
      int32_t tx = (int32_t)(g % 80) - origin, ty = (int32_t)(g / 80) - origin;
      uint32_t shape[8] = {(uint32_t)tx, (uint32_t)ty, 1, 1, g, g, 0, 1};
      memcpy(f, shape, 32);
      at[g] = total;
      n[g] = rnd(3) ? 1 + rnd(8) : 1 + rnd(most);
      for (uint32_t i = 0; i < n[g]; ++i, ++total) {
        int32_t v[4];
        int32_t span = i % 4 ? 60 : 600;
        v[0] = rnd(512); v[1] = rnd(512);
        v[2] = v[0] + (int32_t)rnd(2 * span) - span; v[3] = v[1] + (int32_t)rnd(2 * span) - span;
        for (int k = 0; k < 4; ++k) l[4 * total + k] = v[k] + 512 * (k & 1 ? ty : tx);
      }
    }
    id<MTLCommandQueue> queue = [dev newCommandQueue];
    uint32_t worst = 0;
    NSMutableData *cpu = [NSMutableData dataWithLength:256ul * groups];
    uint32_t *want = (uint32_t *)cpu.mutableBytes;
    for (uint32_t i = 0; i < 64 * groups; ++i) {
      uint32_t g = i / 64;
      want[i] = expected(((const Shape *)shapes.contents)[g], (const int4 *)lines.contents + ((uint32_t *)offsets.contents)[g], ((uint32_t *)counts.contents)[g], i % 64);
    }
    // ONE=963: that group alone, 100 dispatches of one threadgroup.
    if (const char *one = getenv("ONE")) {
      const uint32_t g = std::min<uint32_t>(uint32_t(atoi(one)), groups - 1);
      uint32_t wrong[64] = {0}, value[64] = {0};
      for (int run = 0; run < 100; ++run) {
        uint32_t params[12] = {0, 1, 1, 1, total, 1, 1, 0, 0, 1, 0, 0};
        memset(out.contents, 0xa5, 256);
        id<MTLCommandBuffer> cb = [queue commandBuffer];
        id<MTLComputeCommandEncoder> c = [cb computeCommandEncoder];
        [c setComputePipelineState:p];
        [c setBuffer:shapes offset:32 * g atIndex:0]; [c setBytes:params length:48 atIndex:1]; [c setBuffer:counts offset:4 * g atIndex:2];
        [c setBuffer:offsets offset:4 * g atIndex:3]; [c setBuffer:lines offset:0 atIndex:5];
        [c setBuffer:out offset:0 atIndex:7];
        [c dispatchThreadgroups:MTLSizeMake(1, 1, 1) threadsPerThreadgroup:MTLSizeMake(64, 1, 1)];
        [c endEncoding]; [cb commit]; [cb waitUntilCompleted];
        if (cb.error) { NSLog(@"%@", cb.error); return 2; }
        const uint32_t *x = (const uint32_t *)out.contents;
        for (uint32_t t = 0; t < 64; ++t) if (x[t] != want[64 * g + t]) { ++wrong[t]; value[t] = x[t]; }
      }
      printf("group %u alone, 100 dispatches:", g);
      bool any = false;
      for (uint32_t t = 0; t < 64; ++t) if (wrong[t]) { any = true; printf(" thread %u wrong %u times, %08x for %08x;", t, wrong[t], value[t], want[64 * g + t]); }
      printf(any ? "\n" : " all right\n");
      return any;
    }
    printf("words of %u that differ between two equal dispatches/from the CPU:", 64 * groups);
    for (int run = 0; run < 8; ++run) {
      memset(out.contents, 0xa5, out.length);
      id<MTLCommandBuffer> cb = [queue commandBuffer];
      id<MTLComputeCommandEncoder> c = [cb computeCommandEncoder];
      [c setComputePipelineState:p];
      for (uint32_t half = 0; half < 2; ++half) {
        uint32_t params[12] = {0, groups, groups, groups, total, 1, 1, 0, half * groups, (half + 1) * groups, 0, 0};
        id<MTLBuffer> b = [dev newBufferWithBytes:params length:48 options:0];
        [c setBuffer:shapes offset:0 atIndex:0]; [c setBuffer:b offset:0 atIndex:1]; [c setBuffer:counts offset:0 atIndex:2];
        [c setBuffer:offsets offset:0 atIndex:3]; [c setBuffer:lines offset:0 atIndex:5];
        [c setBuffer:out offset:0 atIndex:7];
        [c dispatchThreadgroups:MTLSizeMake(groups, 1, 1) threadsPerThreadgroup:MTLSizeMake(64, 1, 1)];
      }
      [c endEncoding]; [cb commit]; [cb waitUntilCompleted];
      if (cb.error) { NSLog(@"%@", cb.error); return 2; }
      const uint32_t *x = (const uint32_t *)out.contents, *y = x + 64 * groups;
      uint32_t d = 0, c1 = 0;
      for (uint32_t i = 0; i < 64 * groups; ++i) { d += x[i] != y[i]; c1 += x[i] != want[i]; }
      printf(" %u/%u", d, c1);
      worst = std::max(worst, std::max(d, c1));
    }
    printf("\n");
    return worst != 0;
  }
}
