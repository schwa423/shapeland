# 001 — Damage representation & frame damage history
Status: Approved (2026-08-17)
Answers: OQ-5; groundwork for OQ-6; partial OQ-9

## Context

Everything in the rendering strategy (plan/background.md, "Rendering
strategy") flows through lists of damage rects: recording them per frame,
unioning them across frames, blitting them, and eventually measuring them.
This doc defines the core types and the bookkeeping that fixes the
full-render-reset wrinkle (OQ-5). It is pure logic with no graphics
dependencies — squarely in the core-portable subset — and is designed to do
its steady-state work with **zero heap allocations**.

## Goals / Non-goals

**Goals:** a `Copy`, fixed-size, heap-free damage-list type with the
operations the frame loop needs; a frame-damage-history mechanism that makes
full renders a non-event; exhaustive unit-testability.

**Non-goals:** computing damage *from the scene graph* (M3); the
full-render-vs-blit threshold policy (M5, OQ-6); disjoint region algebra.

## Design

### `PixelRect`

An axis-aligned rect in integer device pixels: `{ x0, y0, x1, y1 }: i32`,
half-open, empty iff `x1 <= x0 || y1 <= y0`. `Copy + Eq + Hash`.

- Integer device pixels, not scene units: damage is a *framebuffer* concept.
  Scene-space bounds (f32/f64) are converted at the boundary by conservative
  outward rounding.
- Signed rather than unsigned so intermediate math (offsets, conservative
  expansion at edges) can't underflow; rects are clamped to target bounds at
  the point of use (blit/render), not at construction.
- Not `kurbo::Rect` (f64, scene-space semantics, no Eq) — conversion helpers
  live at the crate boundary instead.

### `Damage`

```rust
pub enum Damage {
    /// Damaged rects; empty list ⇒ nothing damaged. May overlap (see below).
    Rects(InlineRects),   // fixed-capacity inline storage, e.g. cap = 15
    /// The entire target is damaged / contents unknown.
    Full,
}
```

`InlineRects` is a fixed-capacity inline vector (`[PixelRect; CAPACITY]` + len).
Hand-rolled (~40 lines) rather than a dependency, so we can guarantee
`Copy` and keep the dependency tree minimal; swapping in `arrayvec` later is
trivial if we grow out of it. With `CAPACITY = 15`, `Damage` is ~256 bytes,
passed and stored by value, never allocating.

Operations:

- `add(rect)` — append; on overflow, **coalesce**: merge the incoming rect
  into the existing rect whose union grows total area least (v1 policy —
  simple O(CAPACITY) scan). `add` never self-collapses to `Full`: `Damage`
  is target-agnostic, so "coverage approaching the full target" isn't its
  question to ask. That collapse is the frameloop's call via
  `coverage_of(target_bounds)` against the OQ-6 threshold — the layer that both
  knows the target and owns the cost model — and a degenerate list costs
  about the same as `Full` at the consumers anyway (near-full-screen
  clamped blits, one disjoint band). Deferring also avoids `Full`'s
  irreversible information loss. Policy is a pluggable detail to be
  measured in M5 (new OQ-17).
- `union(&other)` — used to accumulate multi-frame damage.
- `area()`, `coverage_of(target_bounds) -> f32` — inputs for the OQ-6 threshold.
- `iter_clamped(target_bounds)` — rects clamped to target bounds, empties skipped.
- `disjoint(target_bounds)` — a **pairwise-disjoint view** of the rect list, for
  consumers that require it (vello_hybrid's proposed scissored-render API,
  [PR #1737](https://github.com/linebender/vello/pull/1737), demands
  disjoint rects). Implementation: rasterize the ≤ CAPACITY rects into a coarse
  stack-allocated tile bitmask (e.g. 64×64 ⇒ 512 bytes) and extract rects
  by row-run + vertical merging — zero heap, near-minimal counts on
  realistic damage shapes. The polynomial exact-minimal partition
  (chord-matching) is kept as an *offline test oracle* only. See
  [research/region-representations.md](../research/region-representations.md).

**Overlap policy (v1):** the *stored* rects may overlap; disjointness is a
*view* (`disjoint()`, below), not an invariant. Overlap still isn't assumed
cheap — it costs both consumers: redundant blit bandwidth on the
blit-forward path, and over-coverage on the render path, where the native
scissored-render API (design 002) requires pairwise-disjoint rects, so
stored overlap converts into `disjoint()`'s tile-granular over-coverage
rather than being rasterized twice. Overlap handling therefore belongs
*here*, in the damage crate, where both consumers benefit; punting it to
renderer implementations would leave blit performance on the table and
duplicate logic per backend. v1 mitigations short of exact normalization:
`add()` merges an incoming rect into any existing rect it substantially
overlaps (cheap, bounds the worst cases), and M5's instrumentation measures
residual blit-path overlap and render-path over-coverage separately, so the
OQ-6 cost model reflects both. Exact disjoint decomposition stays out of
the runtime ("pixman-style" = the X.org region algebra slicing a rect set
into non-overlapping horizontal bands — exact, but allocation-hungry and
complex); see `disjoint()` for the cheap approximation used instead.

### Terminology: frame-relative names vs. ages

Two vocabularies describe the same facts, and both are kept deliberately:

- **Frame-relative names** — `current`, `one_ago`, `two_ago` — identify an
  image by its *content*: `one_ago` is "the image holding frame N−1". This
  is the natural vocabulary for prose and conversation.
- **Age** states the same fact as a number: an image whose content is frame
  N−k has age k while frame N is being prepared. This is the vocabulary for
  bookkeeping, because arithmetic ("union the last a−1 frames' damage")
  doesn't enumerate cases the way names do, and it stays well-defined when a
  frame is dropped or a third image shows up.

Translation rule: `one_ago` ⇔ age 1, `two_ago` ⇔ age 2. `current` is the
image being rendered *now*; its age (2 in A/B steady state) says how stale
its contents are, hence what to blit. Convention: names in prose and
variable naming, ages in the math.

### Frame damage history — the OQ-5 fix

Replace the sketch's `one_ago = nullptr` bookkeeping with a **buffer-age
model** (the shape used by `EGL_KHR_buffer_age` / Vulkan incremental
present):

- A ring buffer records the `Damage` rendered in each of the last `K` frames
  (`K` = max image count, 2–3; the ring itself is inline, no heap).
- Each target image tracks its **age**: how many frames since its content
  was rendered. (With strict A/B alternation age is always 2 in steady
  state, but the model generalizes to triple buffering and dropped frames
  for free — this is most of the answer to OQ-9.)
- To reuse an image of age `a`: the blit-forward region is the union of the
  last `a − 1` frames' damage. If `a > K` or any entry is `Full`, the union
  saturates to `Full`.

A full-screen render is then *just a frame whose recorded damage is `Full`* —
no special reset path exists. The `Full` entry ages out of the ring after
`K` frames, so there is no endless full-render loop; the cost of a full
render is exactly one full-target blit (or an equivalent full render) on the
next frame, then the system returns to incremental steady state.

**Worked example (full-render recovery).** Frame N is rendered `Full` into
image X. Frame N+1 renders into image Y — in age terms: Y has age 2, so its
blit-forward region is the union of the last 2−1 = 1 frames' damage, i.e.
frame N's entry, which is `Full`. In frame-relative terms: *blit all of
`one_ago` into `current`, because `one_ago` was fully redrawn.* Then frame
N+1's own damage rects are vector-rendered as usual. Frame N+2 renders into
X; its blit region is just frame N+1's ordinary damage — fully back to
incremental after exactly one whole-screen blit. That one blit is also the
efficient answer: a full-screen *copy* is pure memory bandwidth, far cheaper
than re-*rendering* the frame, and the only saving left on the table —
skipping the subset of pixels frame N+1 re-renders anyway — is precisely the
deferred blit refinement below.

**Blit refinement (deferred):** the blit region could subtract the current
frame's damage, since those pixels are about to be re-rendered anyway.
Correctness doesn't require it (render overwrites the blit), and subtraction
breaks the simple rect representation, so v1 skips it; noted for M5.

### Crate placement

New workspace crate `damage` (pure logic, `#![forbid(unsafe_code)]`, no
graphics deps). Nothing outside it constructs damage semantics ad hoc.
Executing blits is explicitly *not* this crate's job: `damage` says what to
copy; how copies happen (and who owns the images) is design 002's "Blit
execution and image ownership".

## Portability notes

Core-portable by construction: no Vello/wgpu/winit types, no allocations, no
platform dependencies. Usable as-is in a Fuchsia port.

## Testing plan

- Unit tests for rect math, overflow coalescing, saturation.
- **Model-based tests**: mirror every operation against a naive bitmask
  ("set of dirty pixels") model on small targets (e.g. 64×64); assert the
  rect representation always covers at least the model's pixels
  (conservativeness) and report the over-coverage ratio.
- Property tests over random op sequences using the same model as oracle
  (dev-dependency on `proptest`, or a small hand-rolled generator — reviewer
  call).

## Alternatives considered

- `Vec<PixelRect>` with capacity reuse — heap, not `Copy`, allocation churn
  in exactly the per-frame hot path Josh flagged.
- `(origin, extent)` rect representation — the placement/submission form
  (Vulkan `VkRect2D`, wgpu scissor, Metal regions) rather than the algebra
  form. Intersection there needs additions (overflowable) and produces
  negative extents on a miss (unrepresentable unsigned ⇒ branch/saturate),
  whereas min/max corners make every set op pure comparisons with
  inverted-as-empty falling out free. Algebra-heavy libraries (pixman/X11
  boxes, Skia `SkIRect`, kurbo) all pick corners; conversion to
  origin+extent is two adds at the consumer boundary where per-target
  clamping already happens.
- `SmallVec` — silently spills to heap on overflow, which defeats the
  predictability goal; bounded-cap-with-coalesce matches compositor practice.
- Disjoint region algebra — rejected for v1 (see overlap policy).
- Age-less explicit per-image damage sets — more state, and reintroduces the
  reset special case the ring model eliminates.

## Open questions introduced

- **OQ-17 — Coalescing policy under overflow.** Min-area-growth pairwise
  merge vs. global bbox vs. collapse-to-Full; and what `CAPACITY` should be.
  Measure in M5.
