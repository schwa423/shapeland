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

## M1 — Rendering harness *(complete; first implementation track, per D-4)*

Goal: prove the double-buffered blit/damage scheme end-to-end with hardcoded
damage, and build the pixel-testing tooling.

- [x] Design doc: presentation stack (winit + wgpu + vendored vello_hybrid
      with the damage-rects PR; D-5), image lifecycle, blit path,
      damage-history bookkeeping (answers OQ-5, OQ-9) —
      [design/002](../design/002-rendering-harness.md), approved 2026-08-17.
- [x] `shapeland-damage` implements design/001: `DamageRect`, `Damage` with
      inline coalescing storage, disjoint tile-bitmask view, buffer-age
      `DamageHistory`; bitmask-oracle model tests, zero deps, `no_std`.
- [x] Vendored renderer: cargo git dependency on upstream vello at the PR
      #1786 head (which carries #1737 stacked beneath it, plus its own
      `ClearSettings`, so #1783 was not needed); rev pinned in Cargo.toml.
      Validated 2026-08-18: builds on wgpu/Metal, upstream's 5
      `partial_render` byte-exactness tests pass locally.
- [x] Windowed app rendering a Vello scene (`shapeland-harness`: bouncing
      shapes with a-priori damage, F forces a Full frame); headless
      offscreen path for tests (`Engine::headless`).
- [x] Double-buffer loop: `shapeland-frameloop` state machine (blit-forward
      seam + render + history), CPU-grid model tests against a full-render
      oracle at K=2 and K=3; GPU execution in `shapeland-render`.
- [x] `PixelsMatch` tooling (readback, byte-exact compare, PNG diff dumps),
      `SHAPELAND_CHECK_BLITS=1` runtime invariant check, golden-image tests
      per OQ-14 (bless locally with `SHAPELAND_BLESS=1`; GPU tests skip
      loudly without an adapter).
- [x] Perf counters sufficient to later evaluate OQ-6: pixels/rects
      blitted, rendered, copied out, reported by the harness. First
      real numbers (960x640 logical window, retina): ~2.5% of pixels
      touched per frame vs. the full-frame copy-out.
- [ ] Follow-up: migrate the vendored renderer to upstream `vello_gpu`
      (the renamed `vello_hybrid`) once PR #2162 (`RenderOptions::region`)
      merges: rename, adapt to `RenderOptions`, re-check byte-exactness
      (PR #1784 status), and hand it few merged rects rather than the
      tile-granular disjoint view (OQ-17). The August PR stack the pin
      carries was closed unmerged; see the survey's 2026-12-12 update.

## Side track — Spinext *(branch `spinext`, per D-8)*

A Spinel-like renderer built for subgraph reuse, in three
implementations (CPU, SIMD, Metal), developed unattended on the
`spinext` branch per design/003. Progress is tracked on that branch in
`spinext/PROGRESS.md`, not here. Not on the path of M2 to M5; its S2
measurements feed OQ-23.

Work the side track has taken on beyond design/003's first build, each
by its own decision (state as of 2026-12-22; the branch's log has the
detail):

- Retained transforms and level crossing on `metal`: design/017 (D-89)
  and design/018 (D-91), merged. Flattening on lent threads (D-93,
  D-96) is built on a side branch and not merged: its steady frames
  timed slower.
- Early commit of a frame's rasterize chains: design/019 (D-95), merged
  (D-105); its report
  (`spinext/reports/flush-overlap.md`) and doc amendments are written;
  two timing runs of step f4 remain.
- Application-shaped measurements (damage, text, first heavy frame, a
  game-shaped frame): design/020 (D-98), every group built and
  merged; the committed runs and the report (a10) remain.
- Kernel steps that change no behaviour (D-83 item 1): atomics in the
  count and emit stages, a 32-bit segment walk.
- [ ] Per-tile rendering and its coverage rule (design/034, approved, D-156):
  the rule in one merge (r0 to r5, merged 2026-12-25), then the path behind a
  setting (t1 to t10), then one judged comparison (c1). Its coverage memory is held in chunks
  (design/037, approved, D-174), built in the CPU model before t2.
- [ ] Shapeland draws with Spinext (design/038, approved, D-176): s1 to s3,
  after the gradients merge.
- [ ] Spinext copies its render target into Shapeland's window, on the Mac
  (design/039, approved, D-179): p1 and p2, after design/038's s3.
- Research: GPU scaling and a per-tile probe (D-92, D-100;
  `research/spinext-gpu-scaling-findings.md`,
  `research/spinext-gpu-scaling-followup.md`); three application
  studies (D-94; `research/app-damage-swapchain.md`,
  `research/app-ui-framework-text.md`, `research/app-side-scroller.md`);
  timing against the Vello renderers (D-90).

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
- Tracing: Perfetto trace generation for the frame loop — CPU spans via a
  `tracing`-style facade (may land earlier; core-portable crates keep it
  feature-gated), GPU timestamp spans via wgpu-profiler; document the macOS
  Instruments (os_signpost, Metal System Trace) and Xcode Metal GPU capture
  workflow (OQ-20).
  - Brought forward for the Spinext frame loop: design/021 (approved
    2026-12-22, D-104): nested slices, GPU times on the same timeline,
    `trace-diff` between two builds. Steps t1a to t6 (t4 not approved).
    - [x] t1a + t1b (recorder, harness slices, `trace-diff`)
    - [x] t2 (renderer's CPU-side slices; the replay as acceptance)
    - [x] t3 (GPU tracks and flows)
    - [x] t5 (`spinext-simd` slices; lent threads dropped, D-125)
    - [ ] t6 (report drafted, `spinext/reports/tracing.md`; the cost of a
      traced frame still to be measured)
    - [x] t7 (GPU stages placed by paired clock readings, D-129; taken out again, D-180)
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
  Design: design/022 (approved, D-111, amended by D-114 and by design/035, D-155); its probes e1
  and e2 are done. The image item (e3): design/024 (approved, D-116);
  steps i0 to i5 are merged: images on all renderers, the GPU's
  included. Opaque is said per use (D-130). Next: Shapeland's
  own renderer interface (i6), soft shadows in the
  demo (e5) and the report (i7). The effects crate (e4) is merged.
- Integration with an image-based Flatland-like layer model.
- Alternative picture front-ends (e.g. kaleidoscope API).
- Self-documenting shapeland: active-essay-style interactive docs rendered
  by shapeland itself, someday a zoomable doc-browser (OQ-21).
- Text as first-class vector content — text is ultimately paths (OQ-16).
  Demo idea: text as a 2.5D shadow caster — move the lights around while
  animating text properties (weight/italic first; morphing typefaces would be
  sweet, later).
- [ ] One pass over designs, SPEC, code and reports that fills the
  [glossary](glossary.md) and aligns the wording (Josh, 2026-12-25; no date).
- [ ] After per-tile lands: GPU steps side by side again (D-181, OQ-110).
- [ ] After per-tile lands: where failure recovery's 0.1 ms of CPU time goes (D-184).
- [ ] Session layer (M4): checks of client input, refusals told with a reason, the debug
  pattern, previous content in newly filled shapes (D-185).
- [ ] Cleanup, first after per-tile lands: one way to allow small pixel differences in tests
  (OQ-117).
- [ ] Shapeland's scene layer: backgrounds and scrolled content reach past the screen where
  frosted glass needs them (D-189).
- [ ] design/028 step o3, once a real producer exists: record how long a producer waits for
  the CPU's signal after the GPU is done (D-190).
- [ ] Shared levels on against off once more under D-166, in a long quiet run (18 min).
- [ ] After per-tile's comparison: the probe of images against buffers (D-192, OQ-120), before
  anything is built that draws straight into the window image.
- [ ] Vulkan and phones: choose image or buffer for the render target, a blur's steps and kept
  images from timings on the device, compression included (OQ-120).
- [ ] Documentation for newcomers: diagrams, first for `spinext/TESTING.md` (D-195).
- [ ] After per-tile lands: a demo of slow scrolling body text, snapped and unsnapped, for Josh
  to look at; the count for a CJK page (D-196).
