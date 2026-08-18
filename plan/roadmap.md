# Roadmap

High-level sequencing. Every milestone begins with one or more design docs in
`design/`, each approved per [D-1](decisions.md) before implementation.
This file tracks *what* and *in which order*; it deliberately stops short of
implementable designs.

## M0 — Planning & scaffolding *(complete)*

- [x] Distill the initial brain dump into structured planning docs
      (`background.md`, `open-questions.md`, `decisions.md`, this file).
- [x] Collaboration conventions: `CLAUDE.md`, `.claude/skills/design-doc/`.
- [x] Resolve repo naming (OQ-12) — `shapeland` (D-6).
- [x] Cargo workspace skeleton — `shapeland` umbrella + `shapeland-damage`
      / `-frameloop` / `-render` / `-harness`, boundaries per design/002;
      dual Apache-2.0/MIT licensing; `scripts/presubmit.sh`.
- [x] CI: GitHub Actions running fmt/clippy/tests; local presubmit script.
      Both `ubuntu-latest` and `macos-latest`; first green run 2026-08-18.
      Crate names staked on crates.io (`shapeland`, `-damage`, `-frameloop`,
      `-render` at 0.0.1).

## M1 — Rendering harness *(first implementation track, per D-4)*

Goal: prove the double-buffered blit/damage scheme end-to-end with hardcoded
damage, and build the pixel-testing tooling.

- Design doc: presentation stack (winit + wgpu + vendored vello_hybrid
  with the damage-rects PR; D-5), image lifecycle, blit path,
  damage-history bookkeeping (answers OQ-5, OQ-9).
- [x] `shapeland-damage` implements design/001: `DamageRect`, `Damage` with
      inline coalescing storage, disjoint tile-bitmask view, buffer-age
      `DamageHistory`; bitmask-oracle model tests, zero deps, `no_std`.
- Windowed app rendering a Vello scene; offscreen headless harness for tests.
- Double-buffer loop: blit-forward previous damage, vector-render current
  damage (hardcoded rects at this stage).
- `PixelsMatch` tooling + the `DCHECK`-style invariant check; decide
  golden-image strategy (OQ-14).
- Perf counters sufficient to later evaluate OQ-6 (full-render threshold).

## M2 — Toy platform

Goal: the Fuchsia-shaped substrate, pure logic, heavily unit-tested, no
graphics dependencies.

- Design doc: `Kernel`, eventpairs, channel/Sender-Receiver design (OQ-1),
  `Component` runtime (thread + dependency injection), ObjectLinker analog.
- Unforgeability story for toy kernel objects.
- May run in parallel with M1 (see D-4).

## M3 — Shapeland core (single session)

Goal: one component driving a scene through the real API, rendered by M1.

- Design docs: session API (nodes/transforms/content; capability tiers OQ-2),
  `Picture` representation and authoring API (OQ-3), LayerStack fate (OQ-4).
- Scene-graph data structures; present/commit model.
- First real damage computation: path-bounds caching, transform/clip
  propagation, conservative culling (OQ-7).

## M4 — Multi-component composition

Goal: the demo that shows the point — multiple components stitching one
global vector scene.

- Design doc: toy `Scenic`, View/Viewport linking via eventpair tokens,
  `ShapelandFactory` capability gating.
- Demo app: parent component embedding ≥2 child components' fragments.

## M5 — Damage-rect optimization & measurement

Goal: make "near-optimal" quantitative.

- Instrumentation: pixels blitted / rendered / saved per frame.
- Threshold heuristics and overlapping-rect handling (OQ-6).
- Culling of subtrees that are fully clipped or otherwise hidden (e.g.
  fully occluded by an opaque layer above) even when internally dirty.

## M6+ — Explorations *(order TBD, chosen for visual impressiveness)*

- Co-evolve the API front-ends (picture-centric, node-centric,
  factory/capability) with an eye toward expressive elegance, orthogonality,
  and performant implementation — notably capability profiles that *statically*
  keep clients on the layer fast path, preserving bit-identical reuse of the
  previous frame's global transform graph (OQ-15; see background.md
  "Capability tiers as fast-path guarantees" and
  [upstream-flatland2.md](upstream-flatland2.md)).
- 2.5D planes with point lights and projected shadows; 2D↔2.5D transitions
  (OQ-10). Must compose around the renderer, not inside it (Forma
  constraint).
- Effects attached to scene-graph nodes (blur, group opacity; OQ-8, OQ-11).
- Integration with an image-based Flatland-like layer model.
- Alternative picture front-ends (e.g. kaleidoscope API).
- Text as first-class vector content — text is ultimately paths (OQ-16).
  Demo idea: text as a 2.5D shadow caster — move the lights around while
  animating text properties (weight/italic first; morphing typefaces would be
  sweet, later).