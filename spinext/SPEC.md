# Spinext specification

Status: normative. Plan: [design/003](../design/003-spinext.md).

This document defines, exactly, the pixels Spinext produces for a scene.
Every implementation (`cpu`, `simd`, `metal`) must produce the same bytes
for the same input. Rules are numbered R1, R2, ... and properties P1,
P2, ... so that tests and reviews can cite them. "Must" marks a
requirement. Sections marked *informative* explain or illustrate and add
no requirement.

Only section 3 uses floating point. Every later result is defined with
integer arithmetic and stated rounding, so it is fully determined by the
integers that section 3 produces.

## 1. Conventions

**R1 (pixel grid).** Pixel (i, j), for integers i and j, is the square
[i, i+1) × [j, j+1) in pixel units. x grows to the right and y grows
downward. "The closed square of pixel (i, j)" is [i, i+1] × [j, j+1];
"the open square" is (i, i+1) × (j, j+1).

**R2 (subpixel unit).** A subpixel is 1/32 pixel. After preparation
(section 3) every coordinate is an integer number of subpixels. Subpixel
coordinate X lies in pixel column ⌊X / 32⌋.

**R3 (integer notation).** ⌊a / b⌋ for integers a and b > 0 is floor
division (rounds toward −∞; ⌊−1 / 32⌋ = −1). For integers n and d ≠ 0,
rhu(n, d) is the integer nearest to the rational n / d, with ties
rounded toward +∞. It must be computed exactly; with d > 0 it equals
⌊(2n + d) / (2d)⌋, and with d < 0 it equals rhu(−n, −d).

Examples: rhu(1184, 100) = ⌊2468 / 200⌋ = 12 (11.84 rounds to 12);
rhu(32, 64) = ⌊128 / 128⌋ = 1 (0.5 ties up); rhu(−32, 64) =
⌊0 / 128⌋ = 0 (−0.5 ties up to 0); rhu(−32, −64) = rhu(32, 64) = 1.

**R4 (div255).** For an integer v ≥ 0, div255(v) is the integer nearest
to v / 255. Since 255 is odd, v / 255 is never exactly halfway between
two integers, so there is no tie. For 0 ≤ v ≤ 65025 it equals
`(v + 128 + ((v + 128) >> 8)) >> 8`, and implementations may use that
formula. Example: div255(16384) = (16512 + 64) >> 8 = 64 (16384 / 255 =
64.25).

**R5 (colours).** A colour is four bytes (r, g, b, a), each 0..255,
premultiplied by alpha, with r, g, b sRGB-encoded. All arithmetic in
section 6 is on these encoded bytes; there is no conversion to linear
light. A colour with r > a, g > a or b > a is invalid.

**R6 (target format).** A target surface of width W and height H stores
pixel (x, y) at byte offset 4·(y·W + x) as r, g, b, a in that order, for
0 ≤ x < W and 0 ≤ y < H.

**R7 (limits).** An implementation must report an error, and must not
produce output, for any input that exceeds one of these limits:

| Quantity | Limit |
|---|---|
| surface width W and height H | 1 ≤ W, H ≤ 8192 |
| prepared vertex coordinate (subpixels) | \|X\|, \|Y\| ≤ 2^20 (32768 px) |
| transformed control point coordinate (subpixels) | \|32·x\|, \|32·y\| ≤ 2^20, finite |
| prepared segments per fill | ≤ 2^20 |
| instance and group clip offset (pixels) | \|dx\|, \|dy\| ≤ 2^20 |
| clip and damage rectangle coordinates (pixels) | \|v\| ≤ 2^30 |
| instances per frame | ≤ 2^20 |
| groups per frame | ≤ 2^16 |
| group nesting depth | ≤ 32 |
| damage rectangles per frame | ≤ 2^16 |
| opacity | 0..255 |
| image width W_I and height H_I | 1 ≤ W_I, H_I ≤ 8192 |
| image texels | W_I·H_I ≤ 2^25 |
| paint enlargement m | 0..8 |
| paint origin (pixels) | \|ax\|, \|ay\| ≤ 2^20 |
| paints per frame | ≤ the frame's instances |

Every other malformed input named in sections 2 and 3 (non-finite
numbers, invalid colours, invalid group structure, path grammar errors)
is also an error. An error in preparing a fill fails that fill; an error
in a frame fails the whole frame, and the target must then be left
unchanged.

A surface may have 2^26 pixels and an image 2^25 texels, so not every
render fits in an image. Making an image beyond a limit is an error and
makes none. A renderer may hold no images; making one is then an error.
Writing to or releasing an image that is not held, writing a rectangle
that is empty or not inside the image, or bytes that are not the
rectangle's size, or a rectangle of a coverage image whose u0 is not a
multiple of 4 or whose u1 is neither a multiple of 4 nor W_I (chosen so
that every implementation may store four coverage texels a word), is an
error and changes nothing. A frame's paints are checked last, after its
instances, groups, R15's contiguity and its damage rectangles, in list
order, each in this order: its instance exists and is above the previous
paint's; its image is held; its source rectangle is not empty and lies
inside the image; m; the origin. A render into an image must have that
image's size as its surface, the image must be a colour image, and no
paint of the frame may name it.

**R8 (integer ranges, informative consequence of R7).** Within the
limits, every quantity in sections 4 and 5 fits as follows: in R24, h ≤
32, w ≤ 2^21 and the row-cut numerators |2n + d| < 2^44 (i64); in R25,
h·(c − xl)² < 2^47 (i64), and K(c) ≤ 2^26 + 2^12 for c ≤ 32·r + 32,
beyond which R26 needs no K; per-pixel cover |c| ≤ 2^25 and area |a| ≤
2047·2^20 < 2^31 (i32); the coverage accumulator V of section 5
satisfies |V| < 2^32 (i64). Wider integers are one way to compute R24
and R25, not a requirement: any arithmetic that gives the same integers
conforms. Section 6, including the factor of R48, needs only values ≤
65025 + 255, except R50, whose largest intermediate is 255·4S² + 2S² =
66,977,792 at m = 8 and whose |nx|, |ny| are below 2^23: unsigned and
signed 32 bits.

## 2. Scene model

**R9 (path).** A path is a sequence of commands with f64 coordinates:
`MoveTo(p)`, `LineTo(p)`, `QuadTo(c, p)`, `CubicTo(c1, c2, p)`,
`Close`. `MoveTo` starts a subpath. A drawing command (`LineTo`,
`QuadTo`, `CubicTo`) must follow a `MoveTo` or another drawing command;
`Close` must follow a `MoveTo` or a drawing command; after `Close` the
next command must be `MoveTo`. Otherwise the path is invalid (so a path
may not start with `Close` or a drawing command). Every subpath is closed implicitly (R20), whether or not it
ends with `Close`.

**R10 (fill).** A fill is a path, a fill rule (`NonZero` or `EvenOdd`)
and a 2×2 linear transform M = [[m00, m01], [m10, m11]] of f64, mapping
path units to pixels. A fill has no translation; whole-pixel placement
is the instance offset (R12), and a fractional translation must be
folded into the path's coordinates by the caller.

A fill may instead be prepared by R19b. Such a fill is a path, a fill
rule, a level s, a 2×2 transform M as above, and a translation
t = (t_x, t_y) of f64 in pixels, applied after M. Whole-pixel placement
may still be the instance offset (R12).

**R11 (raster).** A raster is the result of rasterizing one fill: its
raster value (R30) together with its fill rule. A raster lives in its own
pixel grid, the grid in which its prepared vertices are expressed.
Placing it in a frame never changes it.

**R49 (image).** An image is a grid of W_I × H_I texels (limits in R7)
of one kind: *colour*, a texel being four bytes r, g, b, a read as a
colour of R5, or *coverage*, a texel being one byte 0..255. Texel
(u, v) has 0 ≤ u < W_I and 0 ≤ v < H_I. Every texel of a new image is
zero. A texel's bytes need not satisfy R5; R50 says what is drawn.

**R12 (instance).** An instance has: a raster; an offset (dx, dy) of
whole pixels; a colour (R5); an opacity 0..255; a clip rectangle
[cx0, cx1) × [cy0, cy1) of whole pixels in surface coordinates; and a
group (0 for the root, or a group index). Raster pixel (i, j) lands on
surface pixel (i + dx, j + dy). The clip may extend past the surface or
be empty (cx0 ≥ cx1 or cy0 ≥ cy1).

An instance may have a paint (R50). Its colour is then still required
and must pass R5; it is used only when the paint's image is a coverage
image.

**R13 (groups).** A frame has groups numbered 1..G. Group g has a parent
p(g) with 0 ≤ p(g) < g (0 is the root), an opacity 0..255, and
optionally a clip: a raster and an offset (dx, dy) of whole pixels. The
chain of an instance in group g is the sequence of groups from the
outermost to g: (g_1, ..., g_k = g) with p(g_1) = 0 and p(g_{m+1}) =
g_m; for the root, the chain is empty. Its length k is the nesting
depth and must be ≤ 32. A group with a clip counts toward the depth
like any other. A clip that names a raster that does not exist is an
invalid group structure (an error, R7). The clip's coverage and its
effect are defined in R48.

**R14 (frame).** A frame has: a surface size W × H; a background colour
(R5); a z-ordered list of instances, first is bottom-most; the groups;
and a list of damage rectangles [x0, x1) × [y0, y1) of whole pixels in
surface coordinates; and a list of paints, each naming one instance, in
increasing instance order, at most one an instance.

**R15 (contiguity).** For every group g, the instances whose chain
contains g must occupy consecutive positions in the instance list (or
none). A frame that breaks this is invalid. A group with no instances is
allowed and has no effect.

**R16 (scene).** A scene is a set of rasters, a set of images and one
frame whose instances, group clips and paints refer to them.

## 3. Preparation

Preparation turns a fill into a list of directed integer line segments.
It is one shared function. It must use only IEEE 754 binary64 (never extended precision) addition,
subtraction, multiplication, division and square root, each correctly
rounded to nearest-even, evaluated in exactly the order written
(parentheses are explicit), with no fused multiply-add and no other
library function, plus the exact operations comparison, `floor`,
`ceil` and conversion between integers and f64. Under these conditions
it gives identical results on every IEEE 754 platform.

**R17 (validation).** The four transform entries must be finite. Every
transformed control point (R18) must have finite coordinates with
|32·x| ≤ 2^20 and |32·y| ≤ 2^20 (each product computed in f64).
Otherwise the fill is in error.

**R18 (transform).** Every point q = (x, y) of the path (end points and
control points) is transformed as

    x' = (m00·x) + (m01·y)
    y' = (m10·x) + (m11·y)

Curves are flattened after transforming their control points, so the
flattening tolerance is in pixels.

Example: M = [[2, 0], [0, 1]], q = (1.5, 2): x' = 3 + 0 = 3, y' = 0 + 2 = 2.

**R19 (flattening).** Let tol = 1/16 pixel. A curve segment from the
current point with transformed control points is replaced by n line
segments through points P_0 (the current point), P_1, ..., P_n (the
segment's end point), where:

- Quadratic, control points (x0, y0), (x1, y1), (x2, y2):

      ux = (x0 − (2·x1)) + x2;  uy = (y0 − (2·y1)) + y2
      m  = sqrt((ux·ux) + (uy·uy))
      n  = max(1, ceil(sqrt(m·4)))

  (Wang's formula for degree 2, sqrt(m / (4·tol)), with 1/(4·tol) = 4.)

- Cubic, control points (x0, y0) ... (x3, y3):

      ux = (x0 − (2·x1)) + x2;  uy = (y0 − (2·y1)) + y2
      vx = (x1 − (2·x2)) + x3;  vy = (y1 − (2·y2)) + y3
      m  = max(sqrt((ux·ux) + (uy·uy)), sqrt((vx·vx) + (vy·vy)))
      n  = max(1, ceil(sqrt(m·12)))

  (degree 3: sqrt(3·m / (4·tol)), with 3/(4·tol) = 12.)

- For 0 < i < n, t = f64(i) / f64(n) and mt = 1 − t. P_i is

  quadratic: with a = mt·mt, b = (2·mt)·t, c = t·t,
  P_i = ((a·x0) + (b·x1)) + (c·x2), and likewise for y;

  cubic: with a = (mt·mt)·mt, b = ((3·mt)·mt)·t, c = ((3·mt)·t)·t,
  d = (t·t)·t, P_i = (((a·x0) + (b·x1)) + (c·x2)) + (d·x3), and likewise
  for y.

- P_0 and P_n are the curve's transformed end points, not evaluated.

Within R17's limits every coordinate is at most 2^15 px in magnitude,
so m ≤ 2^17·√2 < 185365 and n ≤ ceil(sqrt(12·185365)) = 1492.

Example: the quadratic (0, 0), (2, 4), (4, 0) has ux = 0, uy = −8, m = 8,
n = ceil(sqrt(32)) = ceil(5.657) = 6, and P_1 ... P_5 =
(0.6667, 1.1111), (1.3333, 1.7778), (2, 2), (2.6667, 1.7778),
(3.3333, 1.1111) (shown rounded to 4 places; the exact f64 values are
what R20 rounds). A cubic (0, 0), (0, 2), (6, 2), (6, 0) has
u = (6, −2), v = (−6, −2), m = sqrt(40) = 6.3246,
n = ceil(sqrt(75.89)) = 9.

**R20 (vertices and segments).** Every point of a subpath (the `MoveTo`
point, each `LineTo` point, and P_1 ... P_n of each curve) is rounded to
the subpixel grid: for a coordinate v (pixels, f64), let s = v·32 (exact
in f64); the vertex coordinate is the integer nearest to s, ties toward
+∞. It must be computed exactly, for example as r = floor(s), f = s − r
(exact), result r + 1 if f ≥ 0.5 else r. (Computing floor(s + 0.5) is
not exact for every s and must not be used.) Each resulting coordinate
must satisfy |X|, |Y| ≤ 2^20, else the fill is in error.

A subpath with rounded vertices v_0, ..., v_{k−1} yields the closed
polygon v_0 → v_1 → ... → v_{k−1} → v_0: one directed segment for each
consecutive pair, including the closing pair (v_{k−1}, v_0). Segments
whose two end points are equal are dropped.

Examples: 4.6 px: s = 147.19999999999998863, rounds to 147. 0.015625 px:
s = 0.5, rounds to 1. −0.015625 px: s = −0.5, rounds to 0.

**R21 (output).** The prepared fill is the list of directed segments of
all subpaths. Its order carries no meaning (P1). It must hold at most
2^20 segments, else the fill is in error.
Under R19b the 2^20 limit applies to the stored segment count (F2),
known when the path is flattened.

**R22 (degenerate input).** An empty path, a subpath with a single
vertex, and a subpath whose vertices round to one point produce no
segments; the raster is then empty (all zero). A singular transform is
allowed. Coincident, collinear or self-intersecting segments are
allowed and need no special treatment.

**R19b (second preparation).** Section 3's conditions apply to every
f64 operation below. 2^j denotes the f64 of that value; every j used
lies in −1022..1023. rnd(v) is R20's rounding of an f64 v to the
nearest integer, ties toward +∞, computed exactly as R20 states (r =
floor(v), f = v − r, r + 1 if f ≥ 0.5 else r). Integer operations
are exact. Three constants are f64 given by their bits:
K2 = 0x4011111111111111 (the f64 nearest 64/15),
K3 = 0x402999999999999A (the f64 nearest 64/5),
R = 0x3E26A09E667F3BCD (the f64 nearest √2, times 2^−29).

*Flattening.* A path is flattened at a level s as follows, checks in
this order, the first that fails giving the error:

F1. The path must be valid (R9); then s must be finite and s > 0;
then every coordinate of every command must be finite.

F2. For each curve, in path order, with m computed by R19's formulas
from its current point and untransformed control points,
r = sqrt((m·s)·K), K = K2 for a quadratic and K3 for a cubic;
r ≤ 2^20 must hold, and n = max(1, ceil(r)). A curve that fails
r ≤ 2^20 is R21's error of too many segments. The stored vertices of
a subpath are, in order, its `MoveTo` point, each `LineTo` point, and
each curve's P_1 ... P_n, with P_i (0 < i < n) by R19's formulas on
the untransformed control points and P_n the curve's end point. A
subpath of k ≥ 2 stored vertices has k stored segments; of one
vertex, none. After every curve's r has been checked, the path's
stored segment count must be at most 2^20 (R21). Which count the
error of too many segments carries is not specified; conformance
compares only its kind.

F3. Box: x_min, x_max, y_min, y_max over every point of every
command (end points and control points). An empty path has no box
and no stored vertices, and no origin, half-extent or exponent: F4
and F5 do not apply to it. It prepares to no segments under any
placement.

F4. Origin: o_x = (x_min·0.5) + (x_max·0.5), o_y likewise.
Half-extent: h = the largest of (x_max − o_x), (o_x − x_min),
(y_max − o_y), (o_y − y_min).

F5. Exponent: if h = 0, e = 0. Otherwise 2^−960 ≤ h < 2^960 must
hold, and e = E − 29, E the integer with 2^(E−1) ≤ h < 2^E.

F6. Stored points: both coordinates of every stored vertex P must be
finite (the error is F5's). With g_x(v) = rnd((v − o_x)·2^(−e)) and
g_y(v) = rnd((v − o_y)·2^(−e)), q_x = min(max(g_x(P_x), g_x(x_min)),
g_x(x_max)) and q_y = min(max(g_y(P_y), g_y(y_min)), g_y(y_max)): each
stored point is clamped to the box. Where the product given to rnd is
+∞ or −∞, g is that infinity, so the clamp gives the box's edge on
that side. Q_x = max |q_x| and Q_y = max |q_y| over the path (0 if
none).

*Informative.* A curve's P_i, evaluated in f64, can fall outside the
box by rounding when a coordinate is large beside h; the exact point
lies in the box, so the clamp moves a stored point no further from it.
|q_x|, |q_y| ≤ 2^29 by F5, so each fits a signed 32-bit integer.

*Placing.* A flattened path is placed under (M, t) as follows, checks
in this order; the first that fails is the refusal (or error) given.
A refusal is not an error: the fill is not prepared by this rule, and
the caller may prepare it by R19 instead. An empty path is checked by
G1 only and gives no segments.

G1. Error: the four entries of M and t_x, t_y must be finite.

G2. Refusal (level): ‖M‖_F = sqrt(((m00·m00) + (m01·m01)) +
((m10·m10) + (m11·m11))) ≤ s must hold.

G3. Refusal (range): for each corner (x, y) of the box,
x' = ((m00·x) + (m01·y)) + t_x and y' = ((m10·x) + (m11·y)) + t_y
must be finite with |32·x'| ≤ 2^20 − 2 and |32·y'| ≤ 2^20 − 2.

G4. Refusal (origin): Σ_0 = (|m00·o_x| + |m01·o_y|) + |t_x| ≤ 2^36
and Σ_1 = (|m10·o_x| + |m11·o_y|) + |t_y| ≤ 2^36 must hold.
Σ = max(Σ_0, Σ_1).

G5. Refusal (matrix): with k = 39, A_ij = rnd(m_ij·2^(e+5+k)), each
|A_ij| < 2^62; x_o = ((m00·o_x) + (m01·o_y)) + t_x, y_o likewise;
C_x = rnd(x_o·2^(5+k)), C_y = rnd(y_o·2^(5+k)). Every f64 given to
rnd here must be finite.

G6. Refusal (rows): for each row, |A_i0|·Q_x + |A_i1|·Q_y + |C_i| +
2^(k−1) < 2^63, evaluated exactly.

G7. Refusal (budget): ε = ((((‖M‖_F·h)·R) + 2^(25−k)) + 2^−(k+6)) +
(2^−50·Σ) ≤ 2^−8 must hold, each product and sum an f64 operation
evaluated as written.

*Informative.* A non-finite ‖M‖_F fails G2. G6 is implied by G2 to
G5; it stays as the guarantee that no sum below overflows. 2^−50·Σ,
a scaling by a power of two, is exact unless the result is
subnormal.

Each vertex is X = ⌊(S_x + 2^(k−1)) / 2^k⌋ with
S_x = (A00·q_x + A01·q_y) + C_x, likewise Y with row 1, in exact
integer arithmetic; by G6 every product and partial sum is below
2^63 in magnitude. The prepared fill is, for each subpath, the closed
polygon of its vertices in stored order: one segment per stored
segment, zero-length segments kept. Its segments must be in this
order: subpaths in path order, and for a subpath with vertices
v_0, ..., v_{k−1} the segments v_0 → v_1, ..., v_{k−2} → v_{k−1}, then
v_{k−1} → v_0. Conformance compares them in this order (R47); the
raster value does not depend on it (P1).

*Informative.* G3 and G7 imply |X|, |Y| ≤ 2^20 − 1 for every vertex,
so R20's range holds; the level is an input, and the same path, rule
and placement at two levels may give different segments, both
conforming. R17 to R20 and R22's dropping of segments are the first
preparation's alone.

## 4. Rasterization

From here on everything is integer. A prepared segment is
(x0, y0) → (x1, y1) in subpixels.

**R23 (horizontal segments).** A segment with y0 = y1 contributes
nothing.

**R24 (band pieces).** A segment with y0 > y1 is taken as
(x1, y1) → (x0, y0), with sign s = −1; a segment with y0 < y1 is taken
as it is, with s = +1. In the rest of this rule and in R25 and R26,
(x0, y0) → (x1, y1) is the segment so taken, y0 < y1, dx = x1 − x0 and
dy = y1 − y0.

For every multiple of 32, Y, with Y < y1 and Y + 32 > y0, the segment
has one *band piece*, of pixel row j = Y / 32. With

    ya = max(y0, Y),   yb = min(y1, Y + 32),   h = yb − ya
    xa = x0 if ya = y0, otherwise x0 + rhu(dx·(ya − y0), dy)
    xb = x1 if yb = y1, otherwise x0 + rhu(dx·(yb − y0), dy)

the band piece is the straight line (xa, ya) → (xb, yb), and

    xl = min(xa, xb),   xr = max(xa, xb),   w = xr − xl.

A segment has no other band pieces. An implementation may find them
any way it likes if it produces the same integers.

*Informative.* xa and xb are the segment's exact x on the lines y = ya
and y = yb, rounded by rhu: rhu(n + k·d, d) = rhu(n, d) + k, so
x0 + rhu(dx·(y − y0), dy) = rhu(x0·(y1 − y) + x1·(y − y0), dy). Where
ya = y0 or yb = y1 the two forms agree (rhu(0, dy) = 0 and
rhu(dx·dy, dy) = dx), so the two cases of xa and of xb need no test in
an implementation; a cut on a row line shared by two band pieces of a
segment is the same integer in both. 1 ≤ h ≤ 32, and
32·j ≤ ya < yb ≤ 32·j + 32. A band piece is not cut at column lines,
however many it crosses. For a vertical segment, w = 0 in every band
piece.

**R25 (area left of a column line).** For a band piece and an integer
c (R26 uses multiples of 32 only), K(c) is:

- 0, if c ≤ xl;
- h·w + 2·h·(c − xr), if c ≥ xr;
- ⌊h·(c − xl)² / w⌋ otherwise, that is where xl < c < xr. The product
  is exact and the division is R3's floor division; w > 0 here.

Where both of the first two cases apply (w = 0 and c = xl), both give
0. A band piece *crosses* the line x = c when xl < c < xr.

*Informative.* K(c) is twice the area, in square subpixels, of the
part of the band ya ≤ y ≤ yb that lies left of the line x = c and right
of the band piece: a triangle where the line crosses the piece, the
piece's whole triangle and a rectangle where the line is right of it.
Only the third case rounds, downward, by less than one. K does not
depend on which end of the piece is the upper one, and never
decreases as c grows.

**R26 (contribution of a band piece).** For a band piece of pixel row j
and an integer i, let

    T(i) = K(32·i + 32) − K(32·i)
    p = ⌊xl / 32⌋,   r = ⌈xr / 32⌉ = −⌊−xr / 32⌋.

Let q = p if T(p) ≠ 0; otherwise let q be the least integer i > p with

    64·(32·i − xl) + 1024 ≥ ⌈w / h⌉,   ⌈w / h⌉ = −⌊−w / h⌋.

The band piece contributes to pixel (i, j), for every integer i, the
pair

    cover = s·h if i = q, otherwise 0
    area  = −s·T(i) if i < q, otherwise s·(64·h − T(i)).

T(i) = 0 for i < p and T(i) = 64·h for i ≥ r, so the pair is (0, 0) for
every i < p and every i > r; and it is (0, 0) at i = r as well, unless
p = r. So a band piece has contributions other than (0, 0) only in
columns p to r − 1, or in column p alone where p = r (a vertical band
piece on a column line, which contributes (s·h, 0) to the pixel on the
line's right). 0 ≤ T(i) ≤ 64·h, |cover| ≤ 32 and |area| ≤ 2047.

*Informative.* s·T(i) is, but for R25's rounding, twice the area of
the part of pixel (i, j) within the band and right of the band piece,
signed by the segment's direction; by R31 it is all that the band piece
adds to V(i, j), whatever q is. q is not free: the raster value (R29)
and equality of rasters (R30) depend on it; coverage does not. q only
says in which pixel the pair
form carries the cover: a pixel from which on T is never 0, found from
xl, w and h alone, so that every area is at most 2047 in magnitude.

*Why q exists, and what the rule need not say (informative).* If
T(p) = 0 then K(32·p + 32) = 0. Were 32·p + 32 ≥ xr, K there would be
h·w + 2·h·(32·p + 32 − xr), which is 0 only for w = 0 and
xr = 32·p + 32, and then xl = xr would lie in column p + 1, not p. So
32·p + 32 < xr, w > 0, and p + 1 ≤ r − 1. At i = r − 1, with
d = 32·i − xl ≥ 1: w = xr − xl ≤ 32·r − xl = d + 32, so
⌈w / h⌉ ≤ w ≤ d + 32 ≤ 64·d + 1024. The inequality therefore holds at
r − 1; the least i > p at which it holds exists and is at most r − 1,
and no clause naming r is needed. (The left side grows with i, so the
inequality holds from q on.)

*Why the areas are in range (informative).* The inequality at i is
h·(64·d + 1024) ≥ w with d = 32·i − xl, and h·(64·d + 1024) / w is the
rise of h·(c − xl)² / w from c = 32·i to c = 32·i + 32. From q on, T ≥
1: at q = p because T(p) ≠ 0; at i > p, where 32·i + 32 ≤ xr the
unrounded rise is at least 1, so the floor rises, and where 32·i < xr <
32·i + 32, K(32·i) < h·w < K(32·i + 32); from r on T = 64·h. (If T(p) ≠
0 the inequality already holds at p + 1: either 32·p + 32 ≥ xr, and then
w ≤ 32, or h·d² ≥ w for the d ≤ 32 of c = 32·p + 32, and then w / h ≤
32·d.) At a pixel i with p < i < q the inequality fails, so w > 64·d +
1024 > d + 32: the pixel lies wholly within the piece's span and the
rise over it is under 1, so T(i) is 0 or 1; and T(p) = 0 where p < q.
T(i) ≤ 64·h because the unrounded K rises by at most 64·h, an integer,
over one pixel. Hence 0 ≤ 64·h − T(i) ≤ 2047 from q on, and |area| ≤ 1
before it.

*What is as before (informative).* A band piece that crosses no column
line (xr ≤ 32·p + 32) contributes to pixel p alone, cover s·h and
area s·h·((xl − 32·p) + (xr − 32·p)). So vertical edges,
and with them axis-aligned rectangles, have the raster value they had
under the rule this one replaces (cuts at column lines, one piece a
pixel).

**R27 (segment contribution).** A segment contributes the sum of the
contributions of its band pieces. Covers and areas are added per pixel.

**R28 (a band piece lies in its row).** A band piece of row j has
32·j ≤ ya < yb ≤ 32·j + 32, and a segment has at most one band piece
in a pixel row. A band piece contributes only to pixels of its row.

**R29 (raster value).** The raster value of a prepared fill is the
function on all pixels (i, j) of the raster's grid giving the pair
(cover(i, j), area(i, j)): the sums of the covers and areas contributed
to that pixel by all band pieces of all segments. Pixels with no
contribution have (0, 0).

**R30 (canonical content).** The raster value is the canonical content
of a raster. How it is stored (tiles, blocks, segment records, sorting,
merged or unmerged entries) is not specified and must not affect any
output. Two rasters are equal iff their raster values and fill rules
are equal. A raster stored as unmerged records, one a contribution, is
equal to its summed form.

### Properties

**P1 (order independence).** The raster value does not depend on the
order of the segments, nor on the order in which contributions are
added. Each band piece's contributions depend only on its own segment,
and the raster value is a sum of integers, which is commutative and
associative and exact.

**P2 (whole-pixel translation).** Adding (32·dx, 32·dy) to every vertex,
for integers dx and dy, changes the raster value only by moving it:
new(i + dx, j + dy) = old(i, j). Reason: the row lines a segment
crosses shift by whole multiples of 32 with it, so its band pieces have
the same ya − y0, yb − y0 and h in rows moved by dy; a segment's dx and
dy do not change, so each rhu of R24 has the same arguments, and xa, xb,
xl and xr move by exactly 32·dx with w unchanged; then K(c + 32·dx) of
the moved piece is K(c) of the old, T, p, r and q move by dx, and the
pairs are unchanged. (That xa is also the rounding of the exact
crossing rests on rhu commuting with integer shifts, as ties are broken
toward +∞ for every value; round-half-to-even or half-away-from-zero
would not.)

Consequence: placing a retained raster at offset (dx, dy) (R12) gives
exactly the result of rasterizing the fill whose prepared vertices are
moved by (32·dx, 32·dy).

**P3 (closed paths cancel).** For each pixel row j, the covers of a
prepared fill sum to zero across the row: Σ_i cover(i, j) = 0. Reason:
a band piece of row j contributes its cover s·h once, and s·h is its
segment's displacement in y within the strip 32·j ≤ y ≤ 32·j + 32
(R28); horizontal segments have none; the segments form closed polygons
(the end of a segment is the start of the next, and every subpath is
closed by R20); and for any closed polygon the sum of its y
displacements restricted to a horizontal strip is zero, because each
crossing into the strip is matched by a crossing out. Combined with
section 5 this gives: every pixel to the right of all of a row's
contributions, every pixel to the left of them and every row with no
contributions has V = 0 and so coverage 0. In particular coverage is
zero outside the bounding box of the prepared vertices.

**P4 (shared edges).** A segment traversed in the opposite direction,
b → a instead of a → b, is taken by R24 as the same segment with the
opposite sign, so it has the same band pieces, the same K, T and q, and
every contribution negated. So two polygons that share an edge with
opposite orientation have a raster value whose sum equals that of the
polygon with the shared edge removed: no gap and no overlap along the
edge, at the level of raster values and of V (section 5). This holds
for an edge shared as the same segment; an edge shared as segments
split at different points need not cancel exactly, since each segment
is rounded on its own.

## 5. Coverage

**R31 (accumulation).** For a raster with raster value (cover, area),
the accumulated value of pixel (i, j) is

    V(i, j) = 64·Σ_{i' ≤ i} cover(i', j) − area(i, j)

where the sum runs over all pixels of row j at or to the left of i in
the raster's grid (finitely many are nonzero). V(i, j) is the sum of
s·T(i) (R26) over the band pieces of row j. It differs from 2048 times
the integral, over the pixel in square pixels, of the winding number of
the band pieces (R34) by less than one for each band piece that crosses
(R25) one of the pixel's two column lines, x = 32·i and x = 32·i + 32,
and by nothing if none does; a fully covered pixel with winding ±1 has
V = ±2048.

**R32 (NonZero).** v = min(|V|, 2048); coverage = ⌊(255·v + 1024) /
2048⌋ (the nearest integer to 255·v / 2048, ties up).

**R33 (EvenOdd).** v = |V| mod 4096; if v > 2048 then v = 4096 − v;
coverage = ⌊(255·v + 1024) / 2048⌋.

Examples: V = −2048 gives 255 under both rules. V = −1024 (half a
pixel) gives 255·1024/2048 = 127.5, rounded up to 128. V = −3072 (one
layer over the whole pixel and a second over half of it) gives 255
under NonZero, and under EvenOdd v = 3072, then 4096 − 3072 = 1024, so
128. V = −672 gives ⌊(171360 + 1024) / 2048⌋ = 84.

**R34 (winding convention).** The winding number w(p) of a set of
directed segments at point p is the sum, over the segments crossing
the horizontal line through p strictly to the left of p, of +1 for a
segment going down (increasing y) and −1 for one going up. With this
convention, let w' be the winding number of the band pieces. A band
piece adds s to w' at the points of its band to its right, so it adds
to 2048·∫ w' over pixel (i, j) twice the area, in square subpixels, of
the part of the pixel within its band and to its right, times s: this
is s·T(i) but for R25's floors, exactly s·T(i) where the piece crosses
neither of the pixel's column lines, and in every case less than one
above it or below it. R31 gives the band piece's share of V(i, j) as
that same s·T(i): 64·s·h − s·(64·h − T(i)) from q on, where the cover
has been summed, and −(−s·T(i)) before q. So V(i, j) = 2048·∫ w' over
pixel (i, j), up to the floors that R31 names. A clockwise rectangle on
screen (y down) has winding −1 inside, as in example 9.1.

**R35 (exact interior and exterior).** If no prepared segment meets the
open square of a pixel, then V = 2048·w, where w is the winding number
of the prepared polygon anywhere in that open square, and so the
coverage is exactly 255 or 0: 255 under NonZero iff w ≠ 0, 255 under
EvenOdd iff w is odd. In particular a pixel fully inside a simple shape
gets 255 and a pixel fully outside gets 0. Reason: within the closed
band of the pixel's row, a segment that is not horizontal and does not
meet the open square lies wholly at or left of x = 32·i, or wholly at or
right of x = 32·i + 32. So do the two ends of its band piece: each is
the segment's exact point on a row line or rhu of one, and rhu of a
value that is at most (at least) an integer is at most (at least) that
integer. For a band piece with xr ≤ 32·i, K(32·i + 32) − K(32·i) = 64·h
exactly; for one with xl ≥ 32·i + 32, T(i) = 0; neither uses R25's
floor. So V = 64·Σ s·h over the band pieces at or left of the pixel,
which is 2048 times the winding number of the prepared polygon in the
open square.

For a fill made of lines only: rounding moves every vertex by at most
1/64 px in each coordinate, so if the transformed, unrounded polygon
does not meet the open square (i − 1/64, i + 1 + 1/64) ×
(j − 1/64, j + 1 + 1/64), the prepared polygon does not meet the open
square of pixel (i, j) and R35 applies with the unrounded polygon's
winding number.

### Accuracy bound

Let δ = 1/64 px (half a subpixel). For a fill made of lines only, call
the transformed points (exact real values of the f64 results of R18,
before R20's rounding) the *original polygon*, and its winding number
w. For a pixel P let:

- A(P) be the exact covered fraction of P: the area of
  {p ∈ P : w(p) ≠ 0} under NonZero, or {p ∈ P : w(p) odd} under
  EvenOdd;
- n_c(P) be the number of non-horizontal prepared segments meeting the
  closed square of P;
- n_v(P) be the number of edges of the original polygon that have at
  least one end point off the 1/32 grid and that meet the closed square
  of P grown by 1/32 px on every side.

**R36 (bound).** If, within P (except on a set of zero area), w takes at
most two values and those are consecutive integers, then

    |coverage(P) − 255·A(P)| ≤ 1/2 + 255·( n_c(P)·129/8192 + n_v(P)·137/4096 )

in units of coverage levels (1/255). Per segment this is about 4.02
levels for crossing rounding and 8.53 for vertex rounding. For a
polygon whose vertices are already on the 1/32 grid, n_v = 0 and a
pixel crossed by one edge is within 4.52 levels.

*Derivation (informative).*

1. *Final rounding.* R32 and R33 round 255·v/2048 to the nearest
   integer: at most 1/2.
2. *Fill-rule mapping.* Write f_NZ(x) = min(1, |x|) and f_EO(x) for the
   triangle wave with f_EO(x) = |x| on [−1, 1] and period 2. R32 and R33
   compute f(V/2048). Both are 1-Lipschitz. If w takes only the values
   k and k+1 in P, then ∫_P w = k + (area where w = k+1) and
   A(P) = f(∫_P w) exactly (for NonZero both values are ≥ 0 or both ≤ 0;
   for EvenOdd the triangle wave picks the odd part). So the error is at
   most 1/2 + 255·|V/2048 − ∫_P w|.
3. *Split.* Let w' be the winding number of the band pieces (R34) and
   w_r that of the prepared polygon. Then V/2048 − ∫_P w =
   (V/2048 − ∫_P w') + ∫_P (w' − w_r) + ∫_P (w_r − w).
4. *Crossing rounding.* Take one prepared segment and the pixel row
   of P. Within that row's band the segment is a straight line, and its
   band piece is the straight line between the same two heights whose
   ends are moved along x by at most δ each (R24); so at every height
   the two are at most δ apart along x. Each segment changes w' − w_r by
   ±1 between itself and its band piece and by nothing elsewhere, so it
   changes ∫_P (w' − w_r) by at most the area between the two lines
   inside P: at most δ times the height of P, 128/8192 px². The floors
   of R25 change V/2048 − ∫_P w' by less than 1/2048 = 4/8192 px² for a
   band piece that crosses a column line of P, and by nothing for any
   other (R31). The two do not reach their largest values together:
   their sum is at most 128/8192 px². In doubled square subpixels (2048
   to a pixel) the exact share of P is monotone in each end's x, so the
   first term is largest when both ends move by half a subpixel to the
   same side; it is then at most h, and at most 1024/w. For h ≤ 31 the
   sum is below 31 + 1; for w ≥ 65 it is below 16 + 1; for h = 32 and w
   ≤ 64 all cases (xl mod 32, w, side) were computed exactly and none is
   above 32. 32/2048 = 128/8192. A segment that does not meet the closed
   square of P adds neither term: by R35's reason the segment and its
   band piece both lie at or left of P's left column line, or both at or
   right of its right one, within the row's band, so nothing lies
   between them inside P and the piece crosses neither line. So each
   segment counted by n_c adds at most 128/8192 px², which the bound
   rounds up to 129.
5. *Vertex rounding.* w_r − w is the sum, over edges a → b of the
   original polygon, of the winding number of the region swept between
   a → b and its rounded version a_r → b_r. Each point of the edge moves
   by d(t) with |d(t)| ≤ √2·δ, so the swept region meets P only where
   the edge passes within √2·δ < 1/32 px of P. Parametrizing the region
   as e(t) + s·d(t), its area in P is at most |d|·L + δ², where L ≤
   √2·(1 + 4δ) is the length of the edge inside P grown by 1/32 px, and
   |d_b×d_a| ≤ 2δ² bounds the second term; this gives at most
   2δ + 9δ² = 137/4096 px² per edge. Edges with both end points on the
   grid do not move.
6. Sum and multiply by 255.

For fills with curves, R36 applies to the flattened polygon (the points
P_i of R19 taken as exact); Wang's formula keeps that polygon within
1/16 px of the curve, up to f64 evaluation error.

For a fill prepared by R19b, the original polygon is the polygon of the
exact rationals (S_x / 2^39, S_y / 2^39) in subpixels; R36 applies to
it unchanged.

*Observed (informative).* [To be filled by the reference prototype at
step r1, in the form of the sentence this replaces: polygons and pixels
counted, the largest error and the bound there, the largest ratio of
error to bound, the largest error on grid-vertex polygons.]

## 6. Compositing

**R37 (instance coverage).** The coverage of instance k at surface
pixel (x, y) is the coverage (section 5, with the raster's fill rule) of
raster pixel (x − dx, y − dy) if cx0 ≤ x < cx1 and cy0 ≤ y < cy1, and 0
otherwise. It depends on the raster's covers anywhere to the left in
that raster row, including pixels outside the surface, the clip or the
damage.

For an instance painted with an image (R50), the coverage is also 0 at
every pixel outside the paint's footprint.

**R48 (group clip coverage and factor).** For a group g with a clip, the
clip coverage c_g at surface pixel (x, y) is the coverage (section 5,
with the clip raster's fill rule) of clip raster pixel (x − dx, y − dy).
No clip rectangle applies to it. The group's factor at the pixel is

    f_g = div255(c_g·o_g)

For a group without a clip, c_g = 255 and so f_g = o_g at every pixel.
f_g = 255 exactly when c_g = 255 and o_g = 255. A group is *passed
through* at a pixel where f_g = 255, whether or not it has a clip. So a
group without a clip is passed through at every pixel when o_g = 255,
and at none otherwise.

*Note (informative).* A clip acts on a pixel through one number, c_g, and
an instance through its own coverage a, so the two combine as their
product whatever the geometry inside the pixel. The true area of the
intersection can be anywhere from max(0, a + c_g − 255) to min(a, c_g),
so the result can be off by up to a quarter of a pixel's coverage, only
at pixels that both an edge of the clip and an edge of the content
cross (example 9.9). Content whose edge coincides with the clip's edge
is eroded there; content inside a clipped group should extend past the
clip's edge, so that the clip alone supplies the edge. A clip whose
coverage is 0 or 255 everywhere has no such pixel (P5).

**R50 (paint).** A paint is: an instance of the frame; an image; a
source rectangle [u0, u1) × [v0, v1) of its texels, not empty and inside
the image; an origin (ax, ay) of whole pixels in surface coordinates;
an enlargement m, with S = 2^m; and whether the paint is *opaque*, that
is, whether it reads every texel of a colour image as having alpha 255.
Opaque belongs to the paint and not to the image: of two paints of one
image, in one frame too, one may be opaque and the other not. On a
coverage image it has no effect. This rule defines the paint of an
enlargement by 2^m at a whole-pixel origin. Its *footprint* is the
surface pixels [ax, ax + S·(u1 − u0)) × [ay, ay + S·(v1 − v0)); the cut
of R37 belongs to this kind of paint. At surface pixel (x, y):
nx = 2·(x − ax) + 1 − S, i = ⌊nx / 2S⌋, wx = nx − 2S·i;
ny = 2·(y − ay) + 1 − S, j = ⌊ny / 2S⌋, wy = ny − 2S·j. With clamp(k,
n) = min(max(k, 0), n − 1): U0 = u0 + clamp(i, u1 − u0),
U1 = u0 + clamp(i + 1, u1 − u0), V0 = v0 + clamp(j, v1 − v0),
V1 = v0 + clamp(j + 1, v1 − v0). For each byte c of a texel t, the
paint's value is

    p_c = ⌊((2S − wx)·(2S − wy)·t_c(U0, V0) + wx·(2S − wy)·t_c(U1, V0)
          + (2S − wx)·wy·t_c(U0, V1) + wx·wy·t_c(U1, V1) + 2S²) / 4S²⌋

computed exactly. For an opaque paint of a colour image, p_a is then set
to 255. For a colour image, p_r, p_g and p_b are then each replaced by
min(p_c, p_a). At m = 0, wx = wy = 0 and p is t(U0, V0) before those two
steps.

**R38 (source colour).** With coverage cov, instance opacity o and
instance colour (r, g, b, a):

    s   = div255(cov·o)
    src = (div255(r·s), div255(g·s), div255(b·s), div255(a·s))

src is premultiplied: each colour byte is ≤ its alpha, since div255 is
monotone.

For an instance with a paint, p its value at the pixel (R50). Colour
image: s = div255(cov·o) and src = (div255(p_r·s), div255(p_g·s),
div255(p_b·s), div255(p_a·s)). Coverage image, p its one byte:
s = div255(div255(cov·p)·o), and src as above from the instance's
colour.

**R39 (source-over).** Compositing src onto dst gives, for each of the
four channels c:

    out_c = src_c + div255(dst_c·(255 − src_a))

Each result is ≤ 255 and the result is premultiplied when src and dst
are.

**R40 (per-pixel procedure).** The full-frame value F(x, y) of a surface
pixel is computed with a stack of colours and a list of open groups:

1. The stack holds the background colour; no groups are open.
2. For each instance k in z-order, with chain C_k (R13):
   a. While the open groups are not a prefix of C_k, close the
      innermost open group (step 4).
   b. While the open groups are a proper prefix of C_k, open the next
      group g of C_k: if g is passed through at this pixel (R48), it
      becomes open and the stack does not change; otherwise push
      (0, 0, 0, 0).
   c. Composite instance k's src (R38) onto the top of the stack (R39).
3. After the last instance, close all open groups, innermost first.
4. Closing group g: if g was passed through at this pixel, nothing
   else happens. Otherwise pop the top colour t, scale it to
   t' = (div255(t_r·f_g), div255(t_g·f_g), div255(t_b·f_g),
   div255(t_a·f_g)) with f_g of R48, and composite t' onto the new top
   (R39).

F(x, y) is the single colour left on the stack. R15 guarantees that each
group is opened at most once. Nested groups compose: a group's buffer
is composited, scaled by its factor, onto the buffer of the nearest
enclosing group that is not passed through, or onto the root's. An
instance in a group that is passed through composites onto the buffer
of the nearest enclosing group that is not passed through, or onto the
root's. Where f_g = 0 the group and everything in it leave the pixel
unchanged: t' is (0, 0, 0, 0).

**R41 (allowed optimizations).** An implementation may compute F any
way that gives the same bytes. Examples that do (each is exact):

- Skipping an instance whose s is 0 at a pixel: src is (0, 0, 0, 0)
  and R39 gives 0 + div255(dst_c·255) = dst_c.
- Stopping the search downward (front-to-back) below an instance whose
  src_a is 255, within the same stack level: R39 gives out = src
  regardless of dst.
- Stopping the search downward, within the same stack level, below an
  instance with an opaque paint of a colour image, where cov = 255 and
  o = 255: src_a is 255 by R50, with no texel read.
- Skipping a group that no instance covers at that pixel: if it is
  opened its buffer stays (0, 0, 0, 0) and closing it changes nothing,
  and if it is passed through nothing is composited.
- Skipping pixels outside the clip rectangle or where no raster
  contributes.
- Skipping a group with a clip, and every instance and group inside
  it, in a tile where its clip coverage is 0 at every pixel: f_g = 0
  there (R48).
- In a tile where a group's factor is 255 at every pixel (a group of
  opacity 255 with no clip, or with clip coverage 255 throughout the
  tile): compositing its contents directly, with no buffer.
- Lowering a clip that is one rectangle on whole-pixel boundaries
  (coverage 255 at every pixel inside it and 0 outside) to clip
  rectangles, as P5 states.
- Removing a group of opacity 255 that has no clip, as P6 states.

Examples that do not, and must not be used: re-associating blends
(compositing two instances together first), applying a group's opacity
to its children instead of its buffer, merging groups (other than
removing one as P6 states), isolating a group at a pixel where its
factor is 255 (example 9.7 shows a byte that changes), or any other
rounding. Integer source-over is not associative (example 9.5).

### Properties

**P5 (rectangular clips agree).** Let group g have a clip whose
coverage is 255 at every pixel of a whole-pixel rectangle Q and 0 at
every other surface pixel. Then F is the same as for the frame in which
g has no clip and every instance whose chain contains g has its clip
rectangle intersected with Q. Reason: inside Q, f_g = o_g in both
frames. Outside Q the clipped frame has f_g = 0, and in the other frame
every such instance has coverage 0 (R37), so the group's buffer, or the
level it is passed through to, receives nothing from them.

**P6 (an opaque group is no group).** Let group g have opacity 255 and
no clip. Then F is the same as for the frame in which g is removed and
its instances and subgroups belong to p(g). Reason: g is passed through
at every pixel (R48), which is R40 run on that frame. The frame stays
valid: every chain that contained g is one shorter, and each remaining
group's instances stay consecutive (R15).

**P7 (texel copy).** At m = 0, at a pixel of the footprint, the paint's
value is the texel's bytes after R50's last two steps. Reason:
wx = wy = 0, so p_c = ⌊(4·t_c + 2) / 4⌋ = t_c.

**P8 (an image is a group's buffer).** Let group g hold instances k..l,
its subgroups' included, and nothing else. Let a colour image I hold at
each texel the colour R40 has on top of the stack when it closes g at
the pixel that texel lands on, under a paint at m = 0 that is not opaque
and whose footprint contains every surface pixel where f_g ≠ 0; its
texels at pixels where f_g = 255, where R40 gives g no buffer, may be
anything. Replace g, its subgroups and those instances by one instance
in p(g) with that paint, opacity o_g, a clip rectangle that holds the
surface, and as its raster g's clip raster at the clip's offset, or with
no clip a raster of coverage 255 on the footprint. Then F is unchanged
at every pixel where f_g ≠ 255. Reason: there the instance's
s = div255(cov·o) is f_g (R48), its src is t′ of R40 step 4, and both
are composited onto the same level. Where f_g = 255 the group is passed
through and F may differ (example 9.7).

**P9 (whole-pixel move).** Adding (k, l) to a paint's origin gives new
p(x + k, y + l) = old p(x, y): nx and ny depend on x − ax and y − ay
only.

## 7. Damage

**R42 (tile size).** A render uses a tile size T ∈ {4, 8, 16}.

**R43 (growth).** A damage rectangle [x0, x1) × [y0, y1) with x0 ≥ x1 or
y0 ≥ y1 is empty and ignored. Otherwise it grows to

    [T·⌊x0/T⌋, T·⌈x1/T⌉) × [T·⌊y0/T⌋, T·⌈y1/T⌉)

and is then intersected with [0, W) × [0, H). The written set D_T is the
union of the grown rectangles.

**R44 (writes).** A render with tile size T must write exactly the
pixels of D_T, each with its full-frame value F(x, y) (R40). A pixel of
D_T that no instance covers gets the background colour, as R40 gives.
Every pixel of the target outside D_T must keep its previous bytes.
A full-frame render is a render with one damage rectangle [0, W) ×
[0, H).

**R45 (tile-size independence).** D_4 ⊆ D_8 ⊆ D_16, because every
multiple of 16 is a multiple of 8 and every multiple of 8 a multiple of
4, so growing to a coarser tile contains growing to a finer one.
Renders of the same frame onto the same previous target with different
tile sizes must agree on every pixel of D_4, and every pixel any of them writes must equal F. They may
differ on pixels written by one and not another; there they hold F in
one and the previous bytes in the other.

*Informative.* Group clips (R48) and paints (R50) need no rule here: a
pixel's value depends on the scene at that pixel and, for each paint
there, on at most four of its image's texels, so R43 to R45 hold as
written. For m ≥ 1, texel (u, v) of a paint's source rectangle has a
weight above 0 only at pixels (x, y) with
2S·(u − u0) − S ≤ 2·(x − ax) < 2S·(u − u0) + 3S and the same in y; at
m = 0 only at x − ax = u − u0, y − ay = v − v0.

## 8. Invariances and conformance

**R46 (invariance).** For a given scene, previous target and tile size,
the output bytes must not depend on: block or storage layout of rasters;
thread count or scheduling; the order in which memory blocks are
allocated; whether a raster was retained from an earlier frame or
rebuilt; whether instances refer to the same or to equal rasters;
whether a clip raster is also used by an instance; the order of segments
within a fill; how an image's texels were written (an upload, several
uploads, a render, any other means) and when; where and how an image is
stored; whether two paints name one image or two that draw alike (equal
texels in their source rectangles, both colour or both coverage, and for
colour both paints opaque or neither, R50); whether an image was kept
from an earlier frame or made again; or the implementation (`cpu`,
`simd`, `metal`). Across tile sizes they may differ only as R45 allows.

**R47 (conformance properties).** Implementations will be tested for:

1. Preparation: R19 to R20 bit for bit on the worked examples of
   section 9 and the fixtures; R19b bit for bit (the stored points and
   figures of each flattened path, each placed fill's integers or its
   refusal, every vertex, and the prepared fill's segments in order)
   on example 9.10 and on generated paths, levels and placements,
   including each of G2 to G7 at its boundary; errors for every limit
   of R7 and every malformed input, for both.
2. Raster value equality with the `cpu` reference, compared in
   canonical form (R30), for every raster.
3. P1: shuffled segment order gives an equal raster value.
4. P2: moving prepared vertices by whole pixels moves the raster value;
   placing a retained raster at an offset equals rasterizing the moved
   fill.
5. P3 and R35: coverage 0 outside the prepared bounding box; exactly 0
   or 255 where R35 applies.
6. P4: a polygon split along a chord gives raster values that sum to
   the whole polygon's.
7. R36: coverage of polygons against an exact-area oracle, within the
   bound.
8. R40 and R41: whole frames, including groups nested to depth 32,
   byte-identical to `cpu`.
9. R44 and R45: damage-only renders equal the full render on D_T and
   leave every other pixel untouched; tile sizes 4, 8 and 16 agree as
   R45 states.
10. R46: identical bytes across thread counts, repeated runs, and
    frame sequences rendered with and without raster reuse, and with
    fills prepared by R19b from flattened paths kept across frames.
11. R48, R40, P5 and P6: frames with clipped groups byte-identical to
    `cpu`; a whole-pixel rectangular clip against the frame P5 names; a
    group of opacity 255 without a clip against the frame P6 names,
    nested inside an isolated group and around one; and items 9 and 10
    on such frames.
12. R49, R50, R38, P7 to P9: frames with paints of colour and of
    coverage images, opaque paints and others, byte-identical to `cpu`,
    at every m, with texels that break R5, source rectangles inside an
    atlas and footprints partly off the surface; a new image reads zero;
    every error of R7's image rows and text; and items 9 and 10 on such
    frames.

## 9. Worked examples

All numbers below are output of a reference prototype of sections 3 to
7. Coordinates in segment lists are subpixels; "(i, j, cover, area)"
is a band piece's contribution to pixel (i, j) (R26).

### 9.1 Pixel-aligned rectangle

Path `MoveTo(1, 1) LineTo(3, 1) LineTo(3, 2) LineTo(1, 2) Close`,
identity transform, NonZero.

Prepared segments: (32, 32)→(96, 32), (96, 32)→(96, 64),
(96, 64)→(32, 64), (32, 64)→(32, 32).

- (32, 32)→(96, 32) and (96, 64)→(32, 64) are horizontal: nothing.
- (96, 32)→(96, 64): s = +1. One band piece, of row 1 (Y = 32;
  Y = 64 is not below y1): h = 32, xl = xr = 96, w = 0, p = r = 3.
  K(96) = 0 and K(128) = 0 + 2·32·32 = 2048, so T(3) = 2048 ≠ 0 and
  q = 3: cover 32, area 2048 − 2048 = 0. Contribution (3, 1, 32, 0).
- (32, 64)→(32, 32): taken as (32, 32)→(32, 64) with s = −1;
  (1, 1, −32, 0).

Raster value: (1, 1) = (−32, 0), (3, 1) = (32, 0).

Row 1, pixels 0..4: V = 0, −2048, −2048, 0, 0; coverage 0, 255, 255, 0,
0. Rows 0 and 2: V = 0 everywhere. The rectangle is clockwise on
screen, so its winding is −1 (R34).

### 9.2 Triangle with a slanted edge

Path `MoveTo(0.5, 0.25) LineTo(4.6, 1.8) LineTo(0.5, 1.8) Close`,
identity, NonZero.

Vertices: 0.5·32 = 16, 0.25·32 = 8, 4.6·32 = 147.2 → 147,
1.8·32 = 57.6 → 58. Segments: (16, 8)→(147, 58), (147, 58)→(16, 58),
(16, 58)→(16, 8).

Segment (16, 8)→(147, 58), s = +1, dx = 131, dy = 50. It has two band
pieces, of rows 0 and 1, which share the row cut at y = 32:
16 + rhu(131·24, 50) = 16 + rhu(3144, 50) = 16 + 63 = 79 (62.88).

- Row 0: (16, 8)→(79, 32), h = 24, xl = 16, xr = 79, w = 63, p = 0,
  r = 3. K(0) = 0; K(32) = ⌊24·16² / 63⌋ = ⌊6144 / 63⌋ = 97 (97.52);
  K(64) = ⌊24·48² / 63⌋ = ⌊55296 / 63⌋ = 877 (877.71);
  K(96) = 24·63 + 2·24·(96 − 79) = 2328.
- Row 1: (79, 32)→(147, 58), h = 26, xl = 79, xr = 147, w = 68, p = 2,
  r = 5. K(64) = 0; K(96) = ⌊26·17² / 68⌋ = ⌊7514 / 68⌋ = 110 (110.5);
  K(128) = ⌊26·49² / 68⌋ = ⌊62426 / 68⌋ = 918 (918.03);
  K(160) = 26·68 + 2·26·(160 − 147) = 2444.

T(p) ≠ 0 in both, so q = p. With 64·h = 1536 in row 0 and 1664 in
row 1:

| Pixel (i, j) | T(i) | cover | area |
|---|---|---|---|
| (0, 0) | 97 | 24 | 1536 − 97 = 1439 |
| (1, 0) | 877 − 97 = 780 | 0 | 756 |
| (2, 0) | 2328 − 877 = 1451 | 0 | 85 |
| (2, 1) | 110 | 26 | 1664 − 110 = 1554 |
| (3, 1) | 918 − 110 = 808 | 0 | 856 |
| (4, 1) | 2444 − 918 = 1526 | 0 | 138 |

At i = r, T is 64·h and the pair is (0, 0).

Segment (147, 58)→(16, 58): horizontal, nothing.

Segment (16, 58)→(16, 8): taken as (16, 8)→(16, 58) with s = −1;
w = 0, so no cut needs a division, and p = 0, q = 0 in both rows. Row
0: h = 24, T(0) = 2·24·(32 − 16) = 768, contribution
(0, 0, −24, −(1536 − 768) = −768). Row 1: h = 26, T(0) = 832,
contribution (0, 1, −26, −832).

Raster value: (0, 0) = (0, 671), (1, 0) = (0, 756), (2, 0) = (0, 85),
(0, 1) = (−26, −832), (2, 1) = (26, 1554), (3, 1) = (0, 856),
(4, 1) = (0, 138).

| Row | V for pixels 0..5 | Coverage |
|---|---|---|
| 0 | −671, −756, −85, 0, 0, 0 | 84, 94, 11, 0, 0, 0 |
| 1 | −832, −1664, −1554, −856, −138, 0 | 104, 207, 193, 107, 17, 0 |

For example V(0, 0) = 64·0 − 671 = −671, which is 97 − 768, the two
segments' s·T(0); and V(3, 1) = 64·(−26 + 26) − 856 = −856. Row sums
of covers are 24 − 24 = 0 and −26 + 26 = 0 (P3). The exact values of
255·A for the prepared polygon (its lower edge at 58/32, not 1.8) are
83.5, 93.9, 10.5 and 103.6, 207.2, 193.3, 106.5, 17.2.

### 9.3 Overlapping subpaths under each fill rule

Two subpaths, both clockwise: `MoveTo(0, 0) LineTo(2, 0) LineTo(2, 1)
LineTo(0, 1) Close MoveTo(1.5, 0) LineTo(3.5, 0) LineTo(3.5, 1)
LineTo(1.5, 1) Close`.

Contributions: (64, 0)→(64, 32): (2, 0, 32, 0); (0, 32)→(0, 0):
(0, 0, −32, 0); (112, 0)→(112, 32): p = 3, T(3) = 2·32·(128 − 112) =
1024, (3, 0, 32, 2048 − 1024 = 1024); (48, 32)→(48, 0):
(1, 0, −32, −1024).

Row 0, pixels 0..4: V = −2048, −3072, −2048, −1024, 0.

- NonZero: 255, 255, 255, 128, 0.
- EvenOdd: 255, 128, 255, 128, 0. In pixel 1 the left half has winding
  −1 and the right half −2: |V| = 3072, folded to 1024, so 128.

### 9.4 Two overlapping semi-transparent instances

Surface 1 × 1, background (255, 255, 255, 255), root group.

1. Instance A: a raster covering the pixel (coverage 255), colour
   (128, 0, 0, 128) (half-transparent red), opacity 255.
   s = div255(255·255) = 255; src = (128, 0, 0, 128).
   out = (128 + div255(255·127), 0 + div255(255·127),
   0 + div255(255·127), 128 + div255(255·127)) = (255, 127, 127, 255).
2. Instance B: a raster covering the left half (V = −1024, coverage
   128), colour (0, 0, 200, 200), opacity 128.
   s = div255(128·128) = div255(16384) = 64;
   src = (0, 0, div255(12800), div255(12800)) = (0, 0, 50, 50).
   out = (div255(255·205), div255(127·205), 50 + div255(127·205),
   50 + div255(255·205)) = (205, 102, 152, 255)
   (div255(26035) = 102 since 26035/255 = 102.10).

F = (205, 102, 152, 255).

### 9.5 A group with opacity

Background (255, 255, 255, 255). Group 1: parent 0, opacity 128.
Instances, both covering the pixel fully, opacity 255, in group 1:
red (255, 0, 0, 255), then blue (0, 0, 255, 255).

- Open group 1: stack [bg, (0, 0, 0, 0)].
- Red onto (0, 0, 0, 0): (255, 0, 0, 255).
- Blue onto that: (0, 0, 255, 255).
- Close group 1: scale by 128: (0, 0, div255(255·128),
  div255(255·128)) = (0, 0, 128, 128); onto bg:
  (div255(255·127), div255(255·127), 128 + 127, 128 + 127) =
  (127, 127, 255, 255).

F = (127, 127, 255, 255). Putting both instances in the root with
opacity 128 each instead gives (127, 63, 191, 255): red shows through
blue. The group composites its children first, so only blue is visible
through the group's opacity.

Nested: group 1 (parent 0, opacity 200) holds red; group 2 (parent 1,
opacity 100) holds blue, after red. Group 2's buffer (0, 0, 255, 255)
scales to (0, 0, 100, 100) and composites onto group 1's (255, 0, 0,
255), giving (155, 0, 100, 255); scaled by 200 that is (122, 0, 78,
200); onto white: F = (177, 55, 133, 255).

### 9.6 Damage not aligned to tiles

Surface 20 × 12. Damage: [5, 13) × [3, 4); [18, 30) × [10, 11) (extends
past the surface); [7, 7) × [7, 9) (empty, ignored).

| T | Grown rectangles (after clipping to the surface) | Pixels written |
|---|---|---|
| 4 | [4, 16) × [0, 4); [16, 20) × [8, 12) | 64 |
| 8 | [0, 16) × [0, 8); [16, 20) × [8, 12) | 144 |
| 16 | [0, 16) × [0, 12); [16, 20) × [0, 12) | 240 (all) |

For T = 8 the first rectangle grows to [8·⌊5/8⌋, 8·⌈13/8⌉) ×
[8·⌊3/8⌋, 8·⌈4/8⌉) = [0, 16) × [0, 8). Every written pixel gets F;
pixel (2, 2), for example, is written with T = 8 and T = 16 but keeps
its previous bytes with T = 4. Where both write, they agree (R45).

### 9.7 A clipped group

Surface 3 × 1, background (200, 200, 200, 255). Group 1: parent 0,
opacity 255, with a clip whose coverage is 255 at pixel 0, 128 at pixel
1 (the left half, V = −1024) and 0 at pixel 2. Two instances in group
1, both covering all three pixels, opacity 255: A (128, 0, 0, 128),
then B (0, 0, 128, 128).

- Pixel 0: f = div255(255·255) = 255, so group 1 is passed through.
  A onto the background: (128 + div255(200·127), 100, 100, 255) =
  (228, 100, 100, 255). B onto that: (div255(228·127),
  div255(100·127), 128 + div255(100·127), 255) = (114, 50, 178, 255).
- Pixel 1: f = div255(128·255) = 128. Group 1 is opened. A onto
  (0, 0, 0, 0): (128, 0, 0, 128). B onto that: (64, 0, 128, 192).
  Scaled by 128: (32, 0, 64, 96). Onto the background (255 − 96 = 159;
  div255(200·159) = 125): (157, 125, 189, 255).
- Pixel 2: f = 0. The buffer scales to (0, 0, 0, 0): (200, 200, 200,
  255).

F = (114, 50, 178, 255), (157, 125, 189, 255), (200, 200, 200, 255).

Isolating group 1 at pixel 0 would give a different byte: its buffer
(64, 0, 128, 192) composites onto the background as (64 + 49, 49,
128 + 49, 255) = (113, 49, 177, 255), one level lower in three
channels. So a group must not be isolated where f = 255. The same
group with no clip is passed through at all three pixels, and F is
(114, 50, 178, 255) three times (P6).

With group opacity 128 instead: pixel 0 has f = div255(255·128) = 128
and equals pixel 1 above, (157, 125, 189, 255); pixel 1 has
f = div255(128·128) = 64, the buffer scales to (16, 0, 32, 48), and
F = (178, 162, 194, 255) (div255(200·207) = 162).

### 9.8 Nested clips

Background (255, 255, 255, 255), one pixel. Group 1: parent 0, opacity
255, clip coverage 128. Group 2: parent 1, opacity 200, clip coverage
128. Red (255, 0, 0, 255) in group 1, then blue (0, 0, 255, 255) in
group 2, both covering the pixel, opacity 255.

- f_1 = 128, f_2 = div255(128·200) = 100. Both groups are opened.
- Red onto group 1's buffer: (255, 0, 0, 255).
- Blue onto group 2's buffer: (0, 0, 255, 255); scaled by 100:
  (0, 0, 100, 100); onto group 1's: (155, 0, 100, 255).
- Close group 1: scaled by 128: (78, 0, 50, 128); onto white:
  (205, 127, 177, 255).

If group 1's clip coverage is 255 instead, group 1 is passed through:
red composites onto white directly, (255, 0, 0, 255). Group 2 has
opacity 255 in this variant and clip coverage 128, so f_2 = 128; blue
scales to (0, 0, 128, 128) and composites onto the root's buffer:
(127, 0, 128, 255).

### 9.9 Coverage at a clip's edge

One pixel, background (255, 255, 255, 255). Group 1: parent 0, opacity
255, clip coverage 128. One instance in it, red (255, 0, 0, 255),
opacity 255, coverage 128 at the pixel.

- f_1 = 128, so group 1 is opened. The instance has s = div255(128·255)
  = 128 and composites onto (0, 0, 0, 0) as (128, 0, 0, 128).
- Close: scaled by 128, (64, 0, 0, 64); onto white (255 − 64 = 191):
  (255, 191, 191, 255).

The pixel shows red at 64 of 255, a quarter, wherever in the pixel the
clip's half and the instance's half lie. If they are the same half, the
true overlap is a half (128): the edge is eroded. If they are opposite
halves, the true overlap is nothing: red leaks. If the instance covers
the whole pixel (coverage 255), the buffer is (255, 0, 0, 255), scaled
to (128, 0, 0, 128), and F = (255, 127, 127, 255): exactly the clip's
half.

### 9.10 A square placed at a fractional offset

Path `MoveTo(0, 0) LineTo(2, 0) LineTo(2, 1) LineTo(0, 1) Close`,
NonZero, level 2 (R19b). Box [0, 2] × [0, 1]; o = (1, 0.5), h = 1,
e = −28; stored points (−2^28, −2^27), (2^28, −2^27), (2^28, 2^27),
(−2^28, 2^27); Q = (2^28, 2^27); 4 stored segments. Under M = identity
(‖M‖_F = √2 ≤ 2): A = diag(2^16, 2^16), C_y = 2^43. With t = (0.25,
0): C_x = 5·2^42; segments (8, 0) → (72, 0) → (72, 32) → (8, 32) →
(8, 0). With t = (1/64, 0): C_x = 2^44 + 2^38, the first vertex has
S_x = 2^38, a tie, X = 1; segments (1, 0) → (65, 0) → (65, 32) →
(1, 32) → (1, 0), as R19 gives for the path moved by 1/64 (R20's
example).

### 9.11 An enlarged image

A colour image 2 × 1, texels (200, 0, 0, 200) and (0, 0, 100, 255); the
whole image as source; origin (0, 0); m = 1; footprint [0, 4) × [0, 2).
In row 0, ny = −1, j = −1, wy = 3, and V0 = V1 = 0. Pixels 0 to 3: (nx,
i, wx) = (−1, −1, 3), (1, 0, 1), (3, 0, 3), (5, 1, 1); p = (200, 0, 0,
200), (150, 0, 25, 214), (50, 0, 75, 241), (0, 0, 100, 255). For pixel
1, alpha is (3·200 + 255)·4 / 16 = 213.75, so 214. Pixel 1 with coverage
255 and opacity 128 over white: s = 128, src = (75, 0, 13, 107),
F = (223, 148, 161, 255). A coverage paint of value 96 with colour (0,
0, 0, 128), coverage and opacity 255: s = 96, src = (0, 0, 0, 48).
