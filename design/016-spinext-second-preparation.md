# 016 — The second preparation: R19b, `flatten` and the exact transform
Status: Approved (2026-12-18, D-74): the picks on Q1 to Q7; steps p3-t1 to p3-5; the SPEC text is adopted only by the separate decision p3-0
Answers: design/012's build order item 3 (the second preparation and
its conformance checks); the four points
[xform-kernel.md](../spinext/reports/xform-kernel.md) part (a) leaves
to this design; the SPEC amendment OQ-31 still lists as open, as a
proposal the owner adopts by a separate decision (design/012 "What
approval covers", D-58).

## Summary

**The second preparation is two pure functions in `spinext-core`,
`flatten` (once per path and level) and `place` (once per fill and
transform), whose output is an ordinary `PreparedFill`; so `cpu`,
`simd` and `metal` rasterize it unchanged, and no renderer or trait
changes in this piece.** The proposed SPEC text (R19b, and changes to
R10, R21, R36 and R47 item 1) fixes every operation's order and
rounding and closes the report's four gaps and a fifth (the
exponent's range).

The picks:

1. **One range check on the control-point box under (M, t)** (design/012
   Q3 (a), made exact): the four corners transformed with t must lie
   within 2^20 − 2 subpixels. It implies R20's range for every vertex,
   so neither CPU nor GPU checks vertices.
2. **The shift is fixed at k = 39.** Under that range check every row
   sum fits at k = 39 with a factor of about 16 to spare, and every
   other condition favours the largest k, so the search over 35..39
   never selects anything else for an accepted fill [I, derivation in
   "The shift"]. Refusals come only from the error budget (strong
   anisotropy), the origin sum, or the level.
3. **K held as the f64 nearest 64/15 and 64/5**, by bit pattern; 2^−28.5
   as one constant R, the f64 nearest √2 times 2^−29; the budget summed
   left to right; Σ the larger row's sum. These are what both readings
   of the experiment already computed.
4. **The preparation is chosen per fill by the caller,** not by a
   renderer mode; a fill R19b refuses is prepared by R19 (D-57). D-55's
   modes do not enter this piece: no fast variant exists, both modes
   run R19b exactly.
5. **New files beside the old for every conformance input; no
   protected file is edited.**

Steps p3-0 (the SPEC decision) to p3-5 (report); measurement adds
`flatten:` and `place:` blocks to the harness, CPU only.

## Context

design/012 chose the rule (D-58), D-56 put it in integers, D-57 took
the picks. Experiment x12b found the integer kernel inside D-57's
threshold and every vertex equal three ways on 13,372,855 points [M,
xform-kernel.md "Result", "Part (a)"]. Piece 4 (the GPU transform
stage) is a separate design; pieces 1 and 2 are not needed by this one.

## Terms

SPEC's terms (path, fill, prepared fill, segment, vertex, subpixel)
and design/012's (level s, flattened path, grid, shift, first and
second preparation) are used as defined there. Added:

- **R19b**: the proposed SPEC rule for the second preparation.
- **Stored vertex**: a point of a flattened path: each `MoveTo` and
  `LineTo` point, and each curve's P_1 ... P_n (R19's formulas on the
  untransformed control points). **Stored point** q: its integer
  coordinates on the grid.
- **Stored segment**: one per consecutive pair of a subpath's stored
  vertices, closing pair included, zero-length kept.
- **Placement**: (M, t), a 2×2 part and a translation in pixels.
  **Placed fill**: the integers A (2×2) and C (2) for one flattened
  path under one placement. **place**: the per-fill check that makes
  them or refuses.
- **Refusal**: R19b declines a fill; the fill is not in error, and the
  caller may prepare it by R19 (D-57). **Error**: malformed input to
  `flatten` or `place`, as R7 means it.
- **Row sum** of row i: |A_i0|·Q_x + |A_i1|·Q_y + |C_i| + 2^(k−1).
- **Budget** ε: design/012's bound on the distance between a vertex
  before rounding and the exact transform of its stored vertex.
- **Mode** (D-55): conformant or fast, fixed when a renderer is made.
- [M] measured, with its place; [I] inferred, with its basis; places in
  code are file:line at `28d1541`.

## Goals / Non-goals

Goals: the SPEC text as a proposal, word for word; `flatten`, `place`
and the per-point transform in `spinext-core`, `no_std`; `cpu` and
`simd` (and `metal`, through the same `PreparedFill`) running R19b
fills byte-equal; R47 item 1's checks for R19b; the CPU cost of a
transform change with flattening reused, measured.

Non-goals: the GPU transform stage, `FlatId`, `upload_flat`,
`rasterize_flat`, per-path bounds, items found on the GPU (piece 4);
which levels exist and when to reflatten (the retention layer, piece 2
and 4); the demo moving to R19b; any fast variant (D-55); threads (D-57).

## Design

### The SPEC amendment, word for word

**Conclusion: the text below is the proposal. It keeps section 3's f64
conditions, adds three exact constants, fixes the shift at 39, and
specifies the order of every check so that refusals and errors are
the same values in every implementation.** Only the owner adopts it
(D-54, D-56, D-58); step p3-0 is that decision.

> **R10, added.** A fill may instead be prepared by R19b. Such a fill
> is a path, a fill rule, a level s, a 2×2 transform M as above, and a
> translation t = (t_x, t_y) of f64 in pixels, applied after M.
> Whole-pixel placement may still be the instance offset (R12).
>
> **R19b (second preparation).** Section 3's conditions apply to every
> f64 operation below. 2^j denotes the f64 of that value; every j used
> lies in −1022..1023. rnd(v) is R20's rounding of an f64 v to the
> nearest integer, ties toward +∞, computed exactly as R20 states (r =
> floor(v), f = v − r, r + 1 if f ≥ 0.5 else r). Integer operations
> are exact. Three constants are f64 given by their bits:
> K2 = 0x4011111111111111 (the f64 nearest 64/15),
> K3 = 0x402999999999999A (the f64 nearest 64/5),
> R = 0x3E26A09E667F3BCD (the f64 nearest √2, times 2^−29).
>
> *Flattening.* A path is flattened at a level s as follows, checks in
> this order, the first that fails giving the error:
>
> F1. The path must be valid (R9); s must be finite and s > 0; every
> coordinate of every command must be finite.
>
> F2. For each curve, with m computed by R19's formulas from its
> current point and untransformed control points, r = sqrt((m·s)·K),
> K = K2 for a quadratic and K3 for a cubic; r ≤ 2^20 must hold, and
> n = max(1, ceil(r)). The stored vertices of a subpath are, in order,
> its `MoveTo` point, each `LineTo` point, and each curve's P_1 ...
> P_n, with P_i (0 < i < n) by R19's formulas on the untransformed
> control points and P_n the curve's end point. A subpath of k ≥ 2
> stored vertices has k stored segments; of one vertex, none. The
> path's stored segment count must be at most 2^20 (R21).
>
> F3. Box: x_min, x_max, y_min, y_max over every point of every
> command (end points and control points). An empty path has no box
> and no stored vertices; it prepares to no segments under any
> placement.
>
> F4. Origin: o_x = (x_min·0.5) + (x_max·0.5), o_y likewise.
> Half-extent: h = the largest of (x_max − o_x), (o_x − x_min),
> (y_max − o_y), (o_y − y_min).
>
> F5. Exponent: if h = 0, e = 0. Otherwise 2^−960 ≤ h < 2^960 must
> hold, and e = E − 29, E the integer with 2^(E−1) ≤ h < 2^E.
>
> F6. Stored points: for each stored vertex P, q_x = rnd((P_x − o_x)·
> 2^(−e)), q_y likewise. Each fits a signed 32-bit integer.
> Q_x = max |q_x| and Q_y = max |q_y| over the path (0 if none).
>
> *Placing.* A flattened path is placed under (M, t) as follows, checks
> in this order; the first that fails is the refusal (or error) given:
>
> G1. Error: the four entries of M and t_x, t_y must be finite.
>
> G2. Refusal (level): ‖M‖_F = sqrt(((m00·m00) + (m01·m01)) +
> ((m10·m10) + (m11·m11))) ≤ s must hold.
>
> G3. Refusal (range): for each corner (x, y) of the box,
> x' = ((m00·x) + (m01·y)) + t_x and y' = ((m10·x) + (m11·y)) + t_y
> must be finite with |32·x'| ≤ 2^20 − 2 and |32·y'| ≤ 2^20 − 2.
>
> G4. Refusal (origin): Σ_0 = (|m00·o_x| + |m01·o_y|) + |t_x| ≤ 2^36
> and Σ_1 = (|m10·o_x| + |m11·o_y|) + |t_y| ≤ 2^36 must hold.
> Σ = max(Σ_0, Σ_1).
>
> G5. Refusal (matrix): with k = 39, A_ij = rnd(m_ij·2^(e+5+k)), each
> |A_ij| < 2^62; x_o = ((m00·o_x) + (m01·o_y)) + t_x, y_o likewise;
> C_x = rnd(x_o·2^(5+k)), C_y = rnd(y_o·2^(5+k)).
>
> G6. Refusal (rows): for each row, |A_i0|·Q_x + |A_i1|·Q_y + |C_i| +
> 2^(k−1) < 2^63, evaluated exactly.
>
> G7. Refusal (budget): ε = ((((‖M‖_F·h)·R) + 2^(25−k)) + 2^−(k+6)) +
> (2^−50·Σ) ≤ 2^−8 must hold.
>
> Each vertex is X = ⌊(S_x + 2^(k−1)) / 2^k⌋ with
> S_x = (A00·q_x + A01·q_y) + C_x, likewise Y with row 1, in exact
> integer arithmetic; by G6 every product and partial sum is below
> 2^63 in magnitude. The prepared fill is, for each subpath, the closed
> polygon of its vertices in stored order: one segment per stored
> segment, zero-length segments kept. *(Informative.)* G3 and G7 imply
> |X|, |Y| ≤ 2^20 − 1 for every vertex, so R20's range holds; the
> level is an input, and the same path, rule and placement at two
> levels may give different segments, both conforming. R17 to R20 and
> R22's dropping of segments are the first preparation's alone.
>
> **R21, added.** Under R19b the 2^20 limit applies to the stored
> segment count (F2), known when the path is flattened.
>
> **R36, added.** For a fill prepared by R19b, the original polygon is
> the polygon of the exact rationals (S_x / 2^39, S_y / 2^39) in
> subpixels; R36 applies to it unchanged.
>
> **R47 item 1, replaced.** Preparation: R19 to R20 bit for bit on the
> worked examples of section 9 and the fixtures; R19b bit for bit (the
> stored points and figures of each flattened path, each placed fill's
> integers or its refusal, every vertex) on example 9.10 and on
> generated paths, levels and placements, including each of G2 to G7
> at its boundary; errors for every limit of R7 and every malformed
> input, for both.
>
> **9.10 (new) A square placed at a fractional offset.** Path
> `MoveTo(0, 0) LineTo(2, 0) LineTo(2, 1) LineTo(0, 1) Close`, NonZero,
> level 2. Box [0, 2] × [0, 1]; o = (1, 0.5), h = 1, e = −28; stored
> points (−2^28, −2^27), (2^28, −2^27), (2^28, 2^27), (−2^28, 2^27);
> Q = (2^28, 2^27); 4 stored segments. Under M = identity
> (‖M‖_F = √2 ≤ 2): A = diag(2^16, 2^16), C_y = 2^43. With t = (0.25,
> 0): C_x = 5·2^42; segments (8, 0) → (72, 0) → (72, 32) → (8, 32) →
> (8, 0). With t = (1/64, 0): C_x = 2^44 + 2^38, the first vertex has
> S_x = 2^38, a tie, X = 1; segments (1, 0) → (65, 0) → (65, 32) →
> (1, 32) → (1, 0), as R19 gives for the path moved by 1/64 (R20's
> example).

The example's integers are worked by hand from the text [I]; step
p3-t1 confirms them with the independent reference before the owner
adopts the text.

How each of the report's gaps is closed [M, report "Part (a)": "how K =
64/15 is held in f64; the order of the sums in the per-fill check and
in the budget; 2^-28.5 in f64; which row's sum the budget uses"]:

| Gap | Fixed as | Both readings of x12 already do this |
|---|---|---|
| K | bits of the f64 nearest 64/15 (it lies below 64/15) and 64/5 (above) [I, computed] | `gpu_xform.rs:455-456` writes `64.0 / 15.0`, `64.0 / 5.0`, correctly rounded constants |
| order of sums | ‖M‖_F as design/012 parenthesizes; Σ_i left to right; ε left to right | `xform_hooks.rs:145, 147-150, 177-180`; `gpu_xform.rs:137-160` |
| 2^−28.5 | (‖M‖_F·h)·R, one rounding of the product | the hook computes ((‖M‖_F·h)·2^−29)·√2, the test (‖M‖_F·h)·(√2·2^−29): equal bits, scaling by 2^−29 being exact, except where ‖M‖_F·h < 2^−993, where both terms vanish beside 2^−14 [I] |
| row of Σ | the larger | `xform_hooks.rs:154`, `gpu_xform.rs:159` |
| exponent range (a fifth) | F5's 2^−960 ≤ h < 2^960, so 2^(−e) and 2^(e+44) are normal | the test asserts h is not subnormal (`gpu_xform.rs:573`); the hook's `pow2` asserts −1022..1023 (`xform_hooks.rs:104`) |

Also fixed where design/012 is silent [I]: the order of checks; F2's
count test written so that a NaN or ∞ fails (r ≤ 2^20); a single-vertex
subpath (no segment, as R22); the empty path; G1 as an error, G2 to G7
as refusals.

### The shift

**Conclusion: under G3 every row sum fits at k = 39, so k = 39 is the
only shift an accepted fill can have; the SPEC fixes it (Q1).** design/012's
overflow argument ("k drops by about log2 κ") assumed R17 on control
points without t; with design/012 Q3 (a)'s box check under (M, t) the
rows no longer bind [I]:

- The four transformed corners lie within 2^15 px. They are x_o ±
  m_i0·d_x ± m_i1·d_y (d the box's half-sides), so for each row
  W_i = |m_i0|·h_x + |m_i1|·h_y + |x_o| ≤ 2^15 px, up to f64 rounding.
- |A_ij| ≤ |m_ij|·2^(e+44) + 1/2 and Q_x ≤ h_x/g + 1/2, so the row sum is
  at most 2^44·W_i + (|A_i0| + |A_i1|)/2 + 2^29 + 2^38 + 1 < 2^59 + 2^62
  + 2^40 < 2^63, using G5's |A| < 2^62.
- G4 and G7's x_o term do not depend on k; G7's A term 2^(25−k) is
  smallest at k = 39. So no condition passes at a smaller k that fails
  at 39, except G5's |A| < 2^62 for h = 0 (a one-point path) under
  ‖M‖_F ≥ 2^18, which is refused; its prepared fill is empty under R19
  as well.

**The range in which k is at least 37**, for the record: the rows fit
at k when 2^(5+k)·W_i stays below 2^63 less the small terms, that is
W_i below about 2^(58−k) px: 2^21 px at k = 37, 2^20 at 38, 2^19 at 39
[I, the bound above with |A| from G7, at most about 2^36.5]. So k < 37 needs a
transformed path or translation reaching about 2^21 px, which matches
the report's k = 35 and 36 fills (origins 2^21.2 and 2^22.5 px out)
and its finding that R17 alone allows k = 35 at t = 2^22 px [M,
`gpu_xform.rs:434` `r17_alone_allows_k_35`]. G3 keeps W_i ≤ 2^15 px.

G6 stays in the text: it is the overflow guarantee the per-point rule
rests on, O(1) per fill, and its being implied is an inference the
tests try to break (Testing plan), not something the SPEC should
assume.

**What refuses, then:** G2 (the level), G3 (the box beyond R7's range,
including translations past it; such fills may still meet R17 and R20
under R19), G4 (a path far from its own origin whose translation
cancels it, Σ > 2^36 px), and G7: ε > 2^−8 px happens when
‖M‖_F·h > about 2^20.5 px, a path stretched strongly across its long
axis. For a path about 2,000 px across under a near-similarity, that
needs κ of about a thousand, as design/012 found [I].

### Which fills take which preparation

**Conclusion: the caller chooses per fill (the retention layer later;
tests, the harness and examples now); a refusal or error from R19b
leaves the fill to R19 (D-57); a renderer never knows which
preparation made a `PreparedFill`.**

- Options: **(a)** per fill, by the caller (pick); **(b)** per
  renderer, a "preparation mode" fixed at creation. (b) cannot hold:
  D-57 sends refused fills to R19, so any frame may mix both.
- D-55's mode is a different switch: it picks between exact stages and
  fast variants. R19b is exact on every implementation, so both modes
  run it identically and this piece adds no mode type; the switch lands
  with the first approved fast variant [I, D-55, D-57].
- A frame with both kinds needs nothing new from R46: a raster is made
  from a `PreparedFill` whichever rule made it, R46 already requires
  equal bytes across `cpu`, `simd` and `metal` for a scene, and which
  preparation and level a fill took is part of that scene's input (the
  proposed R19b's informative sentence). The tests include mixed frames
  to show it.
- R19b's refusals are exactly G2 to G7. F1, F2, F5 and G1 are errors of
  their functions. The caller treats both alike: prepare by R19, whose
  own errors (R17, R20, R21) are then the fill's.

### The data and the API in `spinext-core`

**Conclusion: one new module, `flat.rs`, with two types and four
functions; `PreparedFill` and the `Renderer` trait are unchanged; the
crate stays `no_std` with `alloc`.**

```rust
/// A path flattened at a level (R19b F1 to F6). Immutable.
pub struct FlatPath {
    pub rule: FillRule,
    pub level: f64,                 // s
    pub bbox: [f64; 4],             // x_min, x_max, y_min, y_max (F3)
    pub origin: [f64; 2],           // o (F4)
    pub half_extent: f64,           // h
    pub exp: i32,                   // e (F5)
    pub q_max: [u32; 2],            // Q_x, Q_y
    pub points: Vec<[i32; 2]>,      // stored points, subpaths in order
    pub subpath_ends: Vec<u32>,     // one past each subpath's last point
}

/// A flattened path's integers under one placement (G5); k is 39.
pub struct Placed { pub a: [i64; 4], pub c: [i64; 2] }

pub fn flatten(path: &Path, rule: FillRule, level: f64) -> Result<FlatPath, Error>;
pub fn place(flat: &FlatPath, m: Transform, t: [f64; 2]) -> Result<Placed, Error>;
pub fn transform_point(p: &Placed, q: [i32; 2]) -> [i32; 2];
pub fn transform_flat(flat: &FlatPath, p: &Placed) -> PreparedFill;
```

- **Size:** 8 bytes per stored point, 4 per subpath, about 90 bytes
  of header; Line's points at one level about 0.6 MB, as design/012
  estimated [I, its 73,709 points; the count at a level is higher, see
  "What to measure"]. `Placed` is 48 bytes. Points are not stored per
  segment: the closing pair is implied by `subpath_ends`, which piece 4
  reads to emit one segment per stored segment.
- **The stored segment count** is a method (sum over subpaths of k for
  k ≥ 2), not a field, so it cannot disagree with the points.
- **`transform_flat`** cannot fail: `place` has checked everything.
  It writes the `PreparedFill` with exact capacity, the count being
  known.
- **Errors:** `Error` (`error.rs:42`) gains variants for F1's
  non-finite point (with its command), an invalid level, F5's extent,
  and one `Refused(Refusal)` with `Refusal::{Level, Range, Origin,
  Matrix, Rows, Budget}`; grammar, `NonFiniteTransform` and
  `TooManySegments` are reused. Q6.
- **Shared evaluation:** R19's point formulas move from the private
  `flatten_quad` and `flatten_cubic` (`prepare.rs:184, 207`) into
  `pub(crate)` functions taking n, used by both `prepare` and
  `flatten`; `prepare`'s output is unchanged, which its existing tests
  pin (Q5).
- **`no_std`:** the row check needs `i128`, which `core` has; the
  square root is `float::sqrt` (D-48); `floor` is `float::floor_i64`.
  Nothing else.
- **Levels:** this piece fixes only that a level is an f64 s > 0 and
  that G2 compares ‖M‖_F with it. Which s exist is the layer's
  (design/012 "Levels"); tests use the smallest power of two at least
  ‖M‖_F, as `gpu_xform.rs:842` does.

**The `Renderer` trait:** options **(a)** nothing in this piece (pick);
**(b)** `upload_flat` and `rasterize_flat` now, with defaults for `cpu`
and `simd`. (a) because the CPU renderers gain nothing from holding a
`FlatPath` until a caller retains them, and piece 4 designs the
methods with the GPU's needs in view.

### `cpu` and `simd`

**Conclusion: neither changes. The second preparation enters each
through `rasterize` and `rasterize_all` with a `PreparedFill` from
`transform_flat`; neither retains anything new.**

- R19b's output differs from R19's only by keeping zero-length
  segments. Both renderers already skip horizontal segments, which
  include zero-length ones (R23; `spinext-cpu/src/rasterize.rs:171`,
  `spinext-simd/src/raster.rs:366`); so does `metal`
  (`spinext-metal/src/raster.rs:154`).
- Byte equalities: `transform_flat` equals the reference bit for bit;
  `simd`'s raster values and frames equal `cpu`'s for R19b fills, at
  every thread count (R46, R47 items 2, 8, 10); `metal`'s too, through
  the same `PreparedFill` (no new GPU code).
- A per-path cache in `cpu` or `simd` (keeping `FlatPath`s by id) is
  piece 4's interface question; nothing here needs it.

### Conformance

**Conclusion: every existing check, fixture, golden and exact-area test
stands unchanged and keeps testing R19; R19b's checks are new files.
No protected file needs an edit.**

| Input | R19b | How |
|---|---|---|
| `fixtures/prepare.json`, check 1 (`conformance/preparation.rs`) | unchanged | they pin R19, which is unchanged |
| new `fixtures/flatten.json` | new | written by the independent reference (below): paths, levels, placements; stored points, figures, integers, refusals, vertices; loaded by a new module, not by `fixtures.rs` |
| `goldens/goldens.txt` | unchanged | |
| new `goldens/goldens-flat.txt` | new | the builtin scenes and corpus scenes through a `PrepareFn` adapter (below), hashed from `cpu` by `goldens::render_scene` (`goldens.rs:643`, public) and frozen |
| `exact_area.rs` | unchanged, reused | R36 for R19b uses the proposed original polygon S/2^39, exact in f64 when |S| < 2^53, so test fills stay within about 2^9 px [I]; the oracle takes f64 polygons (`exact_area.rs:176`) |
| `compare.rs`, `corpus-exceptions.txt` | unchanged | the corpus run under R19b compares with `cpu` exactly, not resvg |
| checks 2 to 11 and 14 | unchanged, rerun | through their public functions with the adapter as `PrepareFn`; `run_all` itself is not used, since its check 1 pins R19 |
| `COUNTERS.md`, `spinext-cpu/tests/counters.rs` | unchanged | `segments` counts a prepared fill's segments; for an R19b fill that includes zero-length ones, as R21 amended counts [I] |

The adapter: `prepare_second(fill) -> Result<PreparedFill, Error>`, a
`PrepareFn` (`spinext-testkit/src/lib.rs`): level the smallest power of
two at least ‖M‖_F, t = (0, 0), `flatten` then `place` then
`transform_flat`; on any R19b refusal or error, `prepare(fill)` (D-57),
counting how often. A second adapter with a seeded fractional t runs
the sequences check, so t is exercised beyond the goldens.

New files: `spinext-testkit/src/flat.rs` (adapters, the R19b check, the
fixture loader, the goldens-flat check), `spinext-testkit/src/flat_reference.rs`,
the two data files, `spinext-core/tests/flatten.rs`, and tests in
`spinext-cpu` and `spinext-simd` calling them. The only edits to
existing files: `spinext-core/src/{lib.rs, error.rs, prepare.rs}` and
the testkit's `lib.rs` (two `pub mod` lines); none is protected. Adding
`Error` variants could break an exhaustive `match` in a protected file;
`fixtures.rs:282` matches a tuple, not every variant [I, read], and
step p3-1 confirms the workspace compiles with protected files
untouched.

**D-62 and the demo's clipper.** The clipper (`demo/clip.rs`, doc at
1-35) prepares only oversized fills, those with a control point past
2^14 px from their anchor (`OVERSIZED_PX`, `clip.rs:47`), by its own
copy of R18 to R20, and shortens kept segments past R7's range (D-62's
up to 4 coverage levels). R19b never shortens: G3 refuses any box past
2^20 − 2 subpixels, so its vertices are always in range. So the clipper
and D-62 stay with the first preparation, unchanged; a fill the
clipper does not touch may take R19b. A clipper over stored points
(exact integer vertices beyond R7's range, then clipped) would need a
k below 39 and is a later design [I]. The demo still folds the
fractional phase into the path (`demo/frame.rs:669-689`); moving it to
t is the retention layer's, not this piece's.

**design/011.** It restructures `prepare` into passes with a reusable
`Preparer` (design/011 "Step rs1") and is held (D-52). The two meet at
R19's evaluation: rs1 makes `flatten_quad` and `flatten_cubic` take n,
which this piece's extraction also does. Whichever lands second uses
the other's functions; neither changes `prepare`'s bits. `flatten`
needs no `Preparer`: its counts give the exact output size before any
evaluation (no dedup, no shrink rule), so it allocates its two vectors
once [I].

### Steps

**Conclusion: six steps; tests first by a different agent (design/003,
D-19); every step after p3-1 adds files only; the switch between
preparations lands in the testkit's adapter (p3-3) and the harness's
blocks (p3-4).**

| Step | Builds | Must pass | Additive |
|---|---|---|---|
| p3-0 | the owner's decision on the SPEC text; the main session applies it to `SPEC.md` | a recorded decision | doc |
| p3-t1 | test agent: `flat_reference.rs`, `fixtures/flatten.json`, `spinext-core/tests/flatten.rs`, testkit `flat.rs` checks, all ignored; example 9.10 confirmed | reference agrees with example 9.10 and with `gpu_xform.rs`'s reference on its sources where both apply; tests compile and fail at `unimplemented!` | yes |
| p3-1 | builder: `Error` variants, shared R19 evaluation, `flatten`, `FlatPath` | flatten tests un-ignored pass; check 1, `prepare.rs` unit tests, goldens, conformance unchanged (corpus required); clippy `no_std` for `aarch64-linux-android`; protected files untouched | no: core edits |
| p3-2 | builder: `place`, `transform_point`, `transform_flat` | reference equality on fixtures, seeded placements and corpus; every G-boundary case | yes |
| p3-3 | builder: adapters; R19b checks 2 to 11, 14 on `cpu`, `simd`, `metal`; mixed frames; `goldens-flat.txt` from `cpu` | `simd` and `metal` equal to `cpu`, all thread counts; goldens-flat frozen and matched | yes |
| p3-4 | builder: harness units `flatten:` and `place:` | A/A on the new blocks establishes nothing; outputs hash stable | yes |
| p3-5 | measurement run and report `spinext/reports/second-preparation.md` | as "What to measure" | doc |

## Testing plan

**Conclusion: an independent 128-bit reference, by-hand cases at every
boundary, seeded and corpus sweeps, equality of every implementation,
and a mutation per rule; the reference and tests come from a different
agent than the code (D-19).**

- **By hand:** example 9.10; ties at ±0.5 subpixel (toward +∞, as
  `xform_hooks.rs` tests at 761); h = 0; a single-vertex subpath; a
  zero-length `LineTo` kept; the empty path; F2's r just above and at
  2^20; F5 at 2^−960 and 2^960; each of G2 to G7 one ulp either side of
  its bound (G2 with ‖M‖_F = s exactly); a quadratic and a cubic whose r
  lies within an ulp of an integer, so that K's bit pattern decides n.
- **Independent reference:** `flat_reference.rs`, written from this
  document's SPEC text by the test agent, in the manner of
  `gpu_xform.rs:97-245` (i128, Euclidean division, a panic on any
  intermediate at or beyond 2^63), with its own flattener as
  `gpu_xform.rs:552` `store` is. It also checks, in double-double
  (`gpu_xform.rs:679-710`), each vertex before rounding against the
  exact transform of its stored vertex within ε, and records the
  largest ratio (x12a: 0.916 [M, report]).
- **The inferences, tested:** G6 never refuses a fill G2 to G5 accept;
  every accepted fill's vertices satisfy |X|, |Y| ≤ 2^20 − 1. Generated
  near-limit fills (corners at G3's bound, A near 2^62, thin paths
  under strong stretch) try to break both; a counterexample stops the
  run and returns to the owner.
- **Seeded equality:** for seeded paths, levels and placements, `cpu`
  and `simd` (1, 2, and all threads) and `metal` give equal raster
  values and frames, in frames mixing R19 and R19b fills.
- **Corpus and scenes:** the corpus (665 files, 2,331 paths) and the
  multi-app scenes at three granularities [M, report], at two levels
  (the smallest power of two at least ‖M‖_F, and four times it), under
  similarities, shears up to refusal and fractional translations.
- **Mutations** (each run and restored): K2 one ulp up; the origin as
  (x_min + x_max)·0.5; e off by one; rnd ties to even; the shift
  without its tie term; ε with the smaller row's Σ; G3 without t; a
  single-vertex subpath emitting a segment; zero-length segments
  dropped; `place` skipping G6.

## What to measure

**Conclusion: on the CPU, a transform change with flattening reused
replaces `prepare` by `place` plus `transform_flat`; measured as two
new harness units against `prepare:` at the same transforms. The GPU's
clock levels do not enter these rows.**

- **Blocks** (design/009 terms; back-to-back rows judged, D-44):
  `flatten:<scene>` (every fill of Glyph, Line, Paragraph flattened at
  its level, rows `prepare_wall`, `prepare_cpu`, item
  `outputs_sha256`) and `place:<scene>` (paths flattened at setup at
  the level for scale 1.1; each frame alternates every fill between
  scales 1.0 and 1.1, so every frame is a transform change; the timed
  region is `place` and `transform_flat` for every fill). The baseline
  is `prepare:<scene>` with the same alternating transforms, a new
  variant of the existing unit (`workloads/prepare.rs`).
- **Expected** [I, not measured]: `prepare` costs about 11.5 ns per
  segment on Line after D-48 (design/011: about 850 µs for 73,709
  segments); the per-point transform is four 64-bit multiplies and a
  shift, a few ns. So `place:` should be several times faster than
  `prepare:`. Against it: the stored count at a level exceeds R19's at
  the transform in use, by √(16/15) ≈ 1.03 for the tighter tolerance and
  up to 2 for a level 4 times the scale [I, design/012 "Levels"], and
  `cpu`'s and `simd`'s rasterize cost grows with segments. The report
  states both, and the frame-level effect on `cpu` and `simd` as
  `b2b-full` rows with R19b fills, so the trade is visible.
- **Reading:** `place:` against `prepare:` is a ratio of run medians
  within one binary, as x12b computed its ratio.
- **GPU clock levels** (gpu-levels.md, six levels, a light job at the
  lowest): these blocks do no GPU work, so their rows do not depend on
  the clock. The GPU probe around them can still move, and in an A/B
  D-45's drift guard could withhold them for that [I]; whether it does
  is known only from the run.
- **What only piece 4 buys:** the per-point transform moved to the GPU
  (one dispatch, 10 µs at Line's size [M, report]), no per-segment
  upload, no queue walks (606 µs of Line's full redraw [M, design/012
  quoting fp1]), items found on the GPU, and so the transform-change
  frame's wall (design/012's estimate, about 2.2 against 5.62 ms [I]).

## Portability notes

- **Core-portable:** `flatten`, `place` and the per-point rule in
  `spinext-core`, `no_std`, no Metal; the rule after flattening is
  integer-only and ports to any backend, natively or as 32-bit halves
  (D-56, OQ-38).
- **Prototype-only:** R19b itself, a change to Spinext's SPEC.
- **Shapeland's renderer abstraction** gains nothing: no type of this
  piece crosses it; the retention layer that will call `flatten` sits
  below it (D-53).
- **Forma** is untouched and remains a drop-in; a polyline in path
  units is also the form it retains (design/012, OQ-23).

## Alternatives considered

Each lost for the reason given in Q1 to Q7: k's search over 35..39;
R17 without t plus per-vertex R20 checks; K by a division; a
preparation mode per renderer (contradicts D-57's mixed frames);
editing `run_all` and `fixtures.rs` to carry R19b (protected files, no
gain over new modules beside them).

## Open questions introduced

None for `plan/open-questions.md`; OQ-31's "the SPEC amendment
itself" resolves at p3-0.

## Questions for the owner

**Q1. The shift.** (a) Fixed at k = 39 (pick: under G3 no accepted fill
can have another, so the search is untestable text). (b) Keep the
search over 35..39 as design/012 proposed: harmless, k = 39 always in
practice, five more cases to specify and test. (c) Drop G3 for R17
without t, keeping the search: far translations accepted, per-vertex
range checks needed.

**Q2. The range check.** (a) Box corners under (M, t) within 2^20 − 2
subpixels, as G3 (pick: O(1), implies R20 for every vertex with a
margin of about 1.4 subpixels [I]). (b) Corners within 2^20 and a
per-vertex R20 check. (c) R17 on control points as today.

**Q3. K.** (a) The f64 nearest 64/15 and 64/5, by bits (pick: what
both experiment readings used; one multiply). (b) ((m·s)·64)/15 and
((m·s)·64)/5. (c) A dyadic K at least 64/15, such as 137/32: exact,
about 0.3% more segments.

**Q4. The exponent's range.** (a) Error unless 2^−960 ≤ h < 2^960, or
h = 0 (pick: every power of two used is normal; no real path is near
either end). (b) No limit, with scaling written as two steps so every
f64 h works: more text for no content. (c) Bound path coordinates
instead (say |v| ≤ 2^64): also limits paths in tiny units under large
M, which R17 allows.

**Q5. R19's evaluation shared.** (a) Extract it into functions both
preparations call (pick: one copy of the formulas; `prepare`'s tests
pin its bits). (b) A copy in `flat.rs`: no edit to `prepare.rs` while
design/011 is held, two copies to keep equal.

**Q6. Errors.** (a) New `Error` variants, refusals under one
`Refused(Refusal)` (pick: one error type for every Spinext call). (b) A
separate `FlatError`: no risk to exhaustive matches, two types for
callers.

**Q7. Who writes `fixtures/flatten.json`.** (a) The test agent's Rust
reference (pick: independent of the builder; x12a's reference agreed
on 13 million points). (b) Extending the prototype that writes today's
fixtures (`spinext/spec-check/`): a third reading, not known here
whether it extends easily.

## What approval covers

This design, with its picks, for steps p3-t1 to p3-5. It does not
amend `SPEC.md`: the text above is adopted only by the owner's
separate decision (p3-0), which may change it; the steps then follow
the adopted text. No protected file, no change to `cpu`, `simd`,
`metal` or the `Renderer` trait, no fast variant, no change to the
demo.

## Not known

- Whether the inferences G6 never refuses and vertices stay within
  2^20 − 1 survive generated near-limit fills; p3-2's tests settle it.
- The stored count at a level against R19's on the corpus, and how
  often real content meets G7 or G4; the corpus sweep counts them.
- `place:`'s speed against `prepare:`, and the frame-level effect of
  the extra segments on `cpu` and `simd`; p3-5 measures.
- Whether `spinext/spec-check/`'s prototype can generate R19b fixtures
  (not read here); Q7.
- Whether any protected file matches `Error` exhaustively beyond the
  places read; p3-1's build settles it.
