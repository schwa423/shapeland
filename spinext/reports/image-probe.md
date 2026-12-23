# Image probe i0: how `metal` should hold images (design/024)

Run 2026-12-23, 02:46:31 to 02:51:40 PST, Apple M1 Max, on AC power in
high power mode, thermal state nominal, no other GPU client of ours. 16
runs a form, alternating. Probe on branch `spinext-i0` (`f0c8599`, never
merged): R50 in a copy of `composite`, reading texels from a plain buffer,
from a texture view over the buffer's bytes, and from a private texture.
All three equal the CPU reference on 43 frames.

**Result: the plain buffer (Q3's pick) stays. No texture form is faster by
more than 1.5%; the design would have asked the owner at 25%.**

| Block | Form | Median, us | Least to most | Buffer over form | Interval |
|---|---|---|---|---|---|
| `photo-m0/1280x800` | buffer | 330.9 | 328.7 to 342.3 | - | - to - |
| `photo-m0/1280x800` | view | 331.4 | 329.1 to 331.7 | 0.999 | 0.997 to 1.000 |
| `photo-m0/1280x800` | private | 331.6 | 329.6 to 336.5 | 0.998 | 0.995 to 1.000 |
| `photo-m3/1280x800` | buffer | 333.1 | 330.9 to 334.0 | - | - to - |
| `photo-m3/1280x800` | view | 333.8 | 331.5 to 334.6 | 0.998 | 0.995 to 1.001 |
| `photo-m3/1280x800` | private | 334.2 | 331.8 to 334.9 | 0.997 | 0.995 to 1.001 |
| `glyphs/1280x800` | buffer | 576.4 | 574.3 to 587.9 | - | - to - |
| `glyphs/1280x800` | view | 568.5 | 566.0 to 644.4 | 1.014 | 1.013 to 1.015 |
| `glyphs/1280x800` | private | 568.5 | 566.3 to 569.5 | 1.014 | 1.013 to 1.015 |
| `photo-m0/2048x2048` | buffer | 1501.6 | 1436.7 to 1586.7 | - | - to - |
| `photo-m0/2048x2048` | view | 1519.8 | 1455.5 to 1623.0 | 0.988 | 0.978 to 1.020 |
| `photo-m0/2048x2048` | private | 1488.6 | 1436.9 to 1577.8 | 1.009 | 0.996 to 1.032 |
| `photo-m3/2048x2048` | buffer | 1466.9 | 1402.8 to 1534.5 | - | - to - |
| `photo-m3/2048x2048` | view | 1457.0 | 1405.2 to 1575.7 | 1.007 | 0.980 to 1.028 |
| `photo-m3/2048x2048` | private | 1471.5 | 1423.9 to 1562.1 | 0.997 | 0.981 to 1.012 |
| `glyphs/2048x2048` | buffer | 1452.6 | 1390.7 to 1521.4 | - | - to - |
| `glyphs/2048x2048` | view | 1451.6 | 1393.6 to 1560.1 | 1.001 | 0.980 to 1.015 |
| `glyphs/2048x2048` | private | 1461.0 | 1412.0 to 1550.5 | 0.994 | 0.974 to 1.009 |
| `copy/1280x800` | private | 12.0 | 11.0 to 19.2 | - | - to - |
| `copy-alone/1280x800` | private | 12.8 | 12.2 to 13.2 | - | - to - |
| `copy/2048x2048` | private | 38.1 | 35.9 to 39.1 | - | - to - |
| `copy-alone/2048x2048` | private | 37.0 | 36.5 to 38.8 | - | - to - |

- The one established difference is the page of 32,000 glyph cells at
  1280 x 800: textures 1.4% faster (8 us).
- `copy` is what a private texture adds for each new image (a full-screen
  one): 12 and 38 us. It is a lower bound.
- `probe_us` varies between 255 and 551 us between blocks: the GPU's clock
  state differed between blocks, not between the forms of a block, which
  alternate. Compare forms within a block only.
- **One Apple GPU.** A tile-based Vulkan GPU may rank the forms otherwise;
  the first run on such a device repeats this probe.
