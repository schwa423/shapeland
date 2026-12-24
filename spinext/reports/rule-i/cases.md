# Rule I: hand-worked cases (step r0)

Every case is worked from the draft text (`SPEC.md` R23 to R26 and R31
in this directory), then checked against the study's code
(`spinext-cpu/src/rule_i.rs` on branch `spinext-pt1`).

Notation as in the text. Coordinates are subpixels (32 a pixel). A
contribution is written (i, j, cover, area). "V alone" is what the
band piece adds to V(i, j), which is s·T(i); "cov" is the NonZero
coverage that |V alone| would give (R32), only to show the size.
rhu(n, d) = ⌊(2n + d) / (2d)⌋ for d > 0.

How the check against the study's code was made. Nothing was built or
run from the study. (a) I read `band_pieces`, `k`, `t`, `q` and
`contributions` in `rule_i.rs` and followed them by hand for cases 2,
3, 14, 16, 19 and 24, the ones that reach each of their branches (p = r;
a negative floor division; T(p) = 0; the reversed segment). (b)
`check_cases.py` here holds two functions: one written from the text,
one a line-by-line transcription of those five Rust functions,
including the study's "i == r" clause and its loop over p..=r. It
prints every figure below and asserts that the two agree on each case
and on 7,902 random segments (25,271 band pieces; under one second).
A transcription can carry my own misreading, so (b) is weaker than
running the study's tests; step r1's prototype is the real second
implementation.

The text and the study's code differ in form in three places, none in
result: the text has no "i = r" clause (never decisive: the proof is in
R26); the text lists contributions in
columns p to r − 1, the code loops to r and finds (0, 0) there unless
p = r; the text's ⌈w / h⌉ is the code's `-floor_div(-w, h)`.

## Vertical and horizontal

**1. Vertical, inside a pixel.** (16, 0)→(16, 32). s = +1. One band
piece, row 0: h = 32, xa = xb = 16, w = 0, p = 0, r = 1. K(0) = 0;
K(32) = 0 + 2·32·(32 − 16) = 1024. T(0) = 1024 ≠ 0, so q = 0.
Contribution (0, 0, 32, 2048 − 1024 = 1024). V alone: 1024 at pixel 0
(cov 128), 2048 from pixel 1 on. Same pair as the old rule
(cover·(la + lb) = 32·32).

**2. Vertical, on a column line.** (64, 0)→(64, 32). h = 32,
xl = xr = 64, p = r = 2. K(64) = 0, K(96) = 2·32·32 = 2048,
T(2) = 2048, q = 2. Contribution (2, 0, 32, 0): the pixel right of the
line, area 0. Nothing in pixel 1.

**3. Vertical, going up, negative x.** (−16, 32)→(−16, 0). Taken as
(−16, 0)→(−16, 32), s = −1. p = ⌊−16 / 32⌋ = −1, r = ⌈−16 / 32⌉ = 0.
K(−32) = 0, K(0) = 2·32·16 = 1024, T(−1) = 1024, q = −1. Contribution
(−1, 0, −32, −(2048 − 1024) = −1024). V alone: −1024 at pixel −1,
−2048 from pixel 0 on.

**4. Horizontal.** (5, 32)→(90, 32). y0 = y1: nothing (R23).

## Inside one pixel, and ends on grid lines

**5. Inside one pixel.** (4, 3)→(20, 29). h = 26, xl = 4, xr = 20,
w = 16, p = 0, r = 1. No column line is crossed. K(32) = 26·16 +
2·26·(32 − 20) = 416 + 624 = 1040. T(0) = 1040, q = 0. Contribution
(0, 0, 26, 1664 − 1040 = 624) = 26·(4 + 20), the old rule's pair.

**6. Down and right over one column line.** (16, 0)→(48, 32). h = 32,
xl = 16, xr = 48, w = 32, p = 0, r = 2. K(32) = ⌊32·16² / 32⌋ = 256
(exact); K(64) = 32·32 + 2·32·16 = 2048. T(0) = 256, T(1) = 1792,
T(2) = 2048. q = 0. Contributions (0, 0, 32, 1792), (1, 0, 0, 256).
V alone 256, 1792, 2048 (cov 32, 223, 255).

**7. Down and left, the mirror of 6.** (48, 0)→(16, 32). s = +1,
xa = 48, xb = 16, so xl = 16, xr = 48 as in case 6, and every figure
is case 6's: (0, 0, 32, 1792), (1, 0, 0, 256). K does not know which
end is the upper one.

**8. Case 6 reversed.** (48, 32)→(16, 0). Taken as (16, 0)→(48, 32)
with s = −1: (0, 0, −32, −1792), (1, 0, 0, −256). Case 6 negated (P4).

**9. Ends exactly on a column line.** (24, 0)→(32, 32). h = 32,
xl = 24, xr = 32, w = 8, p = 0, r = 1. K(32) = 32·8 + 0 = 256,
T(0) = 256, q = 0. Contribution (0, 0, 32, 1792) = 32·(24 + 32).
Nothing in pixel 1 (T(1) = 2048, area 0).

**10. Starts exactly on a column line.** (32, 0)→(40, 32). xl = 32,
xr = 40, w = 8, p = 1, r = 2. K(32) = 0; K(64) = 32·8 + 2·32·24 =
1792. T(1) = 1792, q = 1. Contribution (1, 0, 32, 256) = 32·(0 + 8).
Nothing in pixel 0.

**11. Ends exactly on a row line; two rows.** (0, 16)→(40, 64).
dx = 40, dy = 48. Y = 0 and Y = 32 (Y = 64 is not below y1).
Cut at y = 32: 0 + rhu(40·16, 48) = rhu(640, 48) = ⌊1328 / 96⌋ = 13
(13.33).
- Row 0: (0, 16)→(13, 32), h = 16, w = 13, p = 0, r = 1.
  K(32) = 16·13 + 2·16·19 = 816. q = 0. (0, 0, 16, 1024 − 816 = 208).
- Row 1: (13, 32)→(40, 64), h = 32, w = 27, p = 0, r = 2.
  K(32) = ⌊32·19² / 27⌋ = ⌊11552 / 27⌋ = 427 (427.85);
  K(64) = 32·27 + 2·32·24 = 2400. T(0) = 427, T(1) = 1973. q = 0.
  (0, 1, 32, 1621), (1, 1, 0, 75).

**12. Through pixel corners.** (0, 0)→(64, 64). Cut at y = 32:
rhu(64·32, 64) = 32, exact. Row 0: (0, 0)→(32, 32), xl = 0, xr = 32,
p = 0, r = 1, K(32) = 32·32 = 1024, (0, 0, 32, 1024). Row 1:
(32, 32)→(64, 64), p = 1, r = 2, (1, 1, 32, 1024). Half of each pixel,
no floor used.

## Ties in the row cut

**13. Tie, dx > 0.** (0, 16)→(1, 48). Cut at y = 32:
rhu(1·16, 32) = ⌊64 / 64⌋ = 1 (0.5 goes up). Row 0: (0, 16)→(1, 32),
h = 16, w = 1, K(32) = 16 + 2·16·31 = 1008, (0, 0, 16, 16). Row 1:
(1, 32)→(1, 48), h = 16, w = 0, K(32) = 2·16·31 = 992,
(0, 1, 16, 32).

**14. Tie, dx < 0.** (0, 16)→(−1, 48). Cut at y = 32:
rhu(−16, 32) = ⌊0 / 64⌋ = 0 (−0.5 goes up). Row 0: (0, 16)→(0, 32),
vertical on the line x = 0: p = r = 0, (0, 0, 16, 0). Row 1:
(0, 32)→(−1, 48), h = 16, xl = −1, xr = 0, w = 1, p = −1, r = 0.
K(0) = 16·1 + 0 = 16, T(−1) = 16, q = −1. (−1, 1, 16, 1024 − 16 =
1008).

## Negative coordinates

**15. Slanted, three rows.** (−50, −40)→(30, 10). dx = 80, dy = 50.
Y = −64, −32, 0. Cuts: at y = −32, −50 + rhu(80·8, 50) = −50 +
rhu(640, 50) = −50 + 13 = −37 (12.8); at y = 0, −50 + rhu(3200, 50) =
−50 + 64 = 14 (exact).
- Row −2: (−50, −40)→(−37, −32), h = 8, w = 13, p = −2, r = −1.
  K(−32) = 8·13 + 2·8·5 = 184. (−2, −2, 8, 512 − 184 = 328).
- Row −1: (−37, −32)→(14, 0), h = 32, w = 51, p = −2, r = 1.
  K(−32) = ⌊32·5² / 51⌋ = ⌊800 / 51⌋ = 15; K(0) = ⌊32·37² / 51⌋ =
  ⌊43808 / 51⌋ = 858 (858.98); K(32) = 32·51 + 2·32·18 = 2784.
  T = 15, 843, 1926; q = −2. (−2, −1, 32, 2033), (−1, −1, 0, 1205),
  (0, −1, 0, 122).
- Row 0: (14, 0)→(30, 10), h = 10, w = 16, p = 0, r = 1.
  K(32) = 160 + 2·10·2 = 200. (0, 0, 10, 440).

**16. Going up and left; T(p) = 0.** (−10, −5)→(−75, −37). Taken as
(−75, −37)→(−10, −5), s = −1, dx = 65, dy = 32. Y = −64, −32. Cut at
y = −32: −75 + rhu(65·5, 32) = −75 + ⌊682 / 64⌋ = −75 + 10 = −65
(10.16).
- Row −2: (−75, −37)→(−65, −32), h = 5, w = 10, p = −3, r = −2.
  K(−64) = 5·10 + 2·5·1 = 60. q = −3. (−3, −2, −5, −(320 − 60) =
  −260).
- Row −1: (−65, −32)→(−10, −5), h = 27, w = 55, p = −3, r = 0.
  K(−64) = ⌊27·1² / 55⌋ = 0, so T(−3) = 0. ⌈55 / 27⌉ = 3; at i = −2:
  64·(−64 + 65) + 1024 = 1088 ≥ 3, so q = −2. K(−32) = ⌊27·33² / 55⌋ =
  ⌊29403 / 55⌋ = 534 (534.6); K(0) = 27·55 + 2·27·10 = 2025.
  T(−2) = 534, T(−1) = 1491. Pixel −3 gets nothing (cover 0, area
  −s·0). (−2, −1, −27, −(1728 − 534) = −1194),
  (−1, −1, 0, −(1728 − 1491) = −237).

## Steep

**17. Steep, three rows.** (10, 0)→(20, 96). dx = 10, dy = 96. Cuts:
y = 32: 10 + rhu(320, 96) = 10 + ⌊736 / 192⌋ = 13 (3.33); y = 64:
10 + rhu(640, 96) = 10 + ⌊1376 / 192⌋ = 17 (6.67). All in pixel
column 0, h = 32 each:
- Row 0: xl = 10, xr = 13, K(32) = 96 + 64·19 = 1312, (0, 0, 32, 736).
- Row 1: xl = 13, xr = 17, K(32) = 128 + 64·15 = 1088, (0, 1, 32, 960).
- Row 2: xl = 17, xr = 20, K(32) = 96 + 64·12 = 864, (0, 2, 32, 1184).
Each area is 32·(xl + xr): the old rule's pairs.

## Wide and shallow

**18. The last pixel entered by one subpixel.** (0, 0)→(33, 1). h = 1,
w = 33, p = 0, r = 2. K(32) = ⌊1024 / 33⌋ = 31 (31.03);
K(64) = 33 + 2·31 = 95. T(0) = 31, T(1) = 64 = 64·h. q = 0.
(0, 0, 1, 33); pixel 1's pair is (0, 0) although the piece enters it:
the floor at x = 32 rounds its true 63.97 up to 64. One contribution.

**19. T(p) = 0, q = p + 1.** (31, 0)→(33, 1). h = 1, xl = 31, xr = 33,
w = 2, p = 0, r = 2. K(32) = ⌊1 / 2⌋ = 0, so T(0) = 0. ⌈2 / 1⌉ = 2; at
i = 1: 64·1 + 1024 = 1088 ≥ 2, q = 1. K(64) = 2 + 2·31 = 64, T(1) = 64.
(1, 0, 1, 0). Pixel 0 gets nothing.

**20. h = 1, w = 200.** (0, 0)→(200, 1). p = 0, r = 7. K at 32, 64, ...,
224: ⌊1024 / 200⌋ = 5, ⌊4096 / 200⌋ = 20, 46, 81, 128, 184, then
200 + 2·24 = 248. T(0..6) = 5, 15, 26, 35, 47, 56, 64. q = 0.
(0, 0, 1, 59), (1, 0, 0, 49), (2, 0, 0, 38), (3, 0, 0, 29),
(4, 0, 0, 17), (5, 0, 0, 8). Pixel 6 (x 192 to 224, the piece ends at
200) has T = 64 and no contribution.

**21. h = 1, w = 5000: q = p + 2.** (0, 0)→(5000, 1). p = 0, r = 157.
K(32) = ⌊1024 / 5000⌋ = 0: T(0) = 0. ⌈5000 / 1⌉ = 5000. i = 1:
64·32 + 1024 = 3072 < 5000. i = 2: 64·64 + 1024 = 5120 ≥ 5000: q = 2.
K(64) = ⌊4096 / 5000⌋ = 0, K(96) = ⌊9216 / 5000⌋ = 1: T(1) = 0,
T(2) = 1. Pixels 0 and 1 get nothing; (2, 0, 1, 63), (3, 0, 0, 62),
(4, 0, 0, 62), ... At the right end K(4928) = 4857, K(4960) = 4920,
K(4992) = 4984, K(5024) = 5000 + 48 = 5048: T(154) = 63, T(155) = 64,
T(156) = 64. Last contributions (153, 0, 0, 1), (154, 0, 0, 1); pixels
155 and 156 get nothing. 153 contributions.

**22. A full row, w = 1000.** (0, 0)→(1000, 32). h = 32, p = 0,
r = 32. K(32) = ⌊32·1024 / 1000⌋ = 32; K(64) = ⌊131072 / 1000⌋ = 131;
K(96) = ⌊294912 / 1000⌋ = 294. T(0) = 32, T(1) = 99, T(2) = 163.
q = 0. (0, 0, 32, 2016), (1, 0, 0, 1949), (2, 0, 0, 1885), ...
K(960) = 29491, K(992) = 31490, K(1024) = 32000 + 64·24 = 33536:
(30, 0, 0, 2048 − 1999 = 49), (31, 0, 0, 2048 − 2046 = 2). 32
contributions, one a column from 0 to 31.

**23. design/023 section 2's case, within R7.** (−1048576, 0)→
(1044772, 1): that case's piece moved 32,768 pixels left, so that both
ends are within R7's 2^20. h = 1, w = 2,093,348, p = −32,768,
r = 32,650. T(p) = 0. With d = 32·i − xl = 32·(i − p), q is the least
i > p with 2048·(i − p) + 1024 ≥ 2,093,348, that is i − p ≥ 1021.64:
q = p + 1022 = −31,746 (design/023's text says 1,019 from p, the study
1,022). The first nonzero T is at i = p + 45 = −32,723: there
K(32·i + 32) = ⌊1472² / 2093348⌋ = ⌊2166784 / 2093348⌋ = 1 and
K(32·i) = ⌊1440² / 2093348⌋ = 0. Before q, T is 0 or 1 (510 of the
1,022 pixels have 1 and so the pair (0, −1)); at q − 1, q, q + 1 the
pairs are (0, −1), (1, 63), (0, 63). T ≥ 1 from q to r. 64,394
contributions in all.

## Worked example 9.2

**24. The slanted segment.** (16, 8)→(147, 58), dx = 131, dy = 50.
Cut at y = 32: 16 + rhu(131·24, 50) = 16 + rhu(3144, 50) =
16 + ⌊6338 / 100⌋ = 79.
- Row 0: h = 24, xl = 16, xr = 79, w = 63, p = 0, r = 3. K(32) =
  ⌊6144 / 63⌋ = 97; K(64) = ⌊55296 / 63⌋ = 877; K(96) = 1512 + 816 =
  2328. T = 97, 780, 1451. q = 0. (0, 0, 24, 1439), (1, 0, 0, 756),
  (2, 0, 0, 85).
- Row 1: h = 26, xl = 79, xr = 147, w = 68, p = 2, r = 5. K(96) =
  ⌊7514 / 68⌋ = 110; K(128) = ⌊62426 / 68⌋ = 918; K(160) = 1768 + 676 =
  2444. T = 110, 808, 1526. q = 2. (2, 1, 26, 1554), (3, 1, 0, 856),
  (4, 1, 0, 138).

**25. The vertical segment.** (16, 58)→(16, 8), s = −1. Row 0: h = 24,
T(0) = 2·24·16 = 768, (0, 0, −24, −768). Row 1: h = 26, T(0) = 832,
(0, 1, −26, −832).

**26. The whole fill.** Raster value: (0, 0) = (0, 671),
(1, 0) = (0, 756), (2, 0) = (0, 85), (0, 1) = (−26, −832),
(2, 1) = (26, 1554), (3, 1) = (0, 856), (4, 1) = (0, 138).

| Row | V, pixels 0..5 | Coverage | Old rule | Exact |
|---|---|---|---|---|
| 0 | −671, −756, −85, 0, 0, 0 | 84, 94, 11, 0, 0, 0 | 84, 96, 11 | 83.46, 93.92, 10.52 |
| 1 | −832, −1664, −1554, −856, −138, 0 | 104, 207, 193, 107, 17, 0 | 104, 207, 192, 104, 17 | 103.59, 207.19, 193.26, 106.45, 17.16 |

These are design/034's figures for step r1 (84, 94, 11 and 104, 207,
193, 107, 17). The exact column is my own computation in rationals of
the prepared triangle's area, not the study's.
