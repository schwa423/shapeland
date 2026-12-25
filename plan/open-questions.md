# Open Questions

Living list of unresolved design and process questions. When a question is
resolved, record the outcome in [decisions.md](decisions.md) and mark it
**Resolved** here (with a pointer) rather than deleting it, so the trail stays
readable. Numbers are stable; add new questions at the bottom of the relevant
section.

## Toy platform

- **OQ-1 — Channel emulation vs. typed Sender/Receiver.** Should `Kernel`
  mint toy Zircon channels (SPSC async byte/struct transport), or typed
  `Sender<Req>`/`Receiver<Req>` pairs modeling FIDL protocols directly
  (possibly two pairs per protocol for bidirectionality)? Or something better?
  Raw channels are lower-level than we may want; typed pairs bake in more
  convenience but stray further from the Zircon shape. Status: **Open** —
  decide in the M2 (toy platform) design doc.

## Shapeland API

- **OQ-2 — Transform capability tiers.** What are the actual capability
  tiers `ShapelandFactory` can grant (`TRANSLATE_ONLY`, `ARBITRARY_3X3` were
  illustrative)? Should tiers cover more than transforms (e.g. effects,
  elevation)? Status: **Open**.
- **OQ-3 — Picture-authoring API(s).** What does the API for
  creating/modifying `Picture`s look like? Retained scene vs. command list?
  Multiple front-ends (e.g. a "kaleidoscope" symmetry API) lowering to one
  renderable representation? Status: **Open**.
- **OQ-4 — Is LayerStack necessary?** A Picture is already a structured
  collection of drawing instructions with transforms. LayerStack's value is
  composing separately-drawn pictures without mutating the transform graph
  (preserving reuse of previously computed global matrices). Keep, drop, or
  merge? Status: **Open**.
- **OQ-15 — Fast-path capability profiles.** Capability restriction as a
  *static performance guarantee* (see background.md "Capability tiers as
  fast-path guarantees"): a profile limited to one `CreateTransform()`, a
  once-only `SetRootTransform()`, `SetTransformContent(LayerStack)`, and
  layer methods keeps a client provably on the layer fast path. Open threads:
  invalidation granularity when *some* clients do mutate topology (global
  recompute vs. per-subtree); do parent-imposed viewport changes (move/resize
  of the embedding) dirty the cached transforms, and whose "fault" is that;
  what other cached subcomputations deserve profile-shaped protection.
  Related upstream note: [upstream-flatland2.md](upstream-flatland2.md).
  Status: **Open**.

## Rendering / damage rects

- **OQ-5 — Full-render reset bookkeeping.** After a full-screen render, naive
  history-nulling causes an endless full-render loop (see
  [background.md](background.md)). Status: **Resolved** (2026-08-17) —
  buffer-age model over a ring of per-frame damage;
  [design/001](../design/001-damage.md), approved.
- **OQ-6 — Full-render threshold heuristic.** At what damage coverage (and
  overlap profile) is regenerating the frame cheaper than fixup-blits?
  Related: merging/decimating overlapping damage rects. The cost model must
  cover *both* consumers of the rect list — blit bandwidth on the
  blit-forward path, and disjointification over-coverage on the render path
  (see design/001 "Overlap policy"). Status: **Open** — needs measurement
  infrastructure first.
- **OQ-7 — Explicit vs. derived damage.** Are damage rects explicit API, or
  derived (e.g. cached path bounds + transform/clip propagation)? Interacts
  with the culling goal: seldom-changing properties should enable cheap
  conservative culling of fully-clipped subtrees. Status: **Open**.
- **OQ-8 — Vello effects/layers status.** What is the current state and
  timeline of Vello's blur/filter/layer support, and how would Vello
  materialize a subtree for a node-attached effect? Needs fresh research
  (web), not training-data recall. Also: status of vello_cpu / hybrid
  renderers as they bear on testing without a GPU. Update (2026-12-12):
  `vello_hybrid` is now `vello_gpu`, upstream's intended primary GPU
  renderer; it renders every layer into its own intermediate texture each
  frame, with nothing retained across frames. Filters/blur status not
  re-researched; see [research/renderer-damage-findings.md](../research/renderer-damage-findings.md). Status: **Open — research
  task**.
  The effects study is done: `research/effects-taxonomy-findings.md`
  (what Vello offers in its section 3.1; options and picks in 1.3 and 6).
  Answered in part by design/022 (D-111), section 2.
- **OQ-9 — Double vs. triple buffering.** Does presentation timing on macOS
  force a third image, and how does that interact with the damage-history
  scheme? Status: **Resolved** (2026-08-17) — own the A/B textures outright
  (ages deterministic, swapchain depth decoupled), copy to the surface each
  frame; the 001 age model generalizes to triple buffering for free if ever
  needed. [design/002](../design/002-rendering-harness.md), approved.
- **OQ-23 — Cross-frame reuse of unchanged subgraphs.** In a stitched
  global scene most subgraphs are unchanged from frame to frame. What can
  be reused rather than recomputed, and at what level? Candidates, from
  cheapest to most invasive: (1) scene-side caches we own: global
  transforms (OQ-15), bounds, culling decisions (OQ-7); (2) renderer-side
  geometry retained per subgraph across frames: Forma keeps flattened
  lines (but re-transforms and re-rasterizes all of them every frame),
  Spinel kept GPU-resident rasters but could only re-place them where they
  were rasterized (translated placement was planned, never implemented;
  now deleted), and `vello_gpu` keeps nothing (it rebuilds its recording every
  frame; an upstream ask, see the survey's ask 5); (3) raster caches:
  render a stable subgraph to a texture we own and draw it back through
  `vello_gpu` external textures
  (PR #1824), exact only under integer translation and in tension with
  background.md's "flattened without intermediate rasterization". The
  renderer survey ([research/renderer-damage-findings.md](../research/renderer-damage-findings.md),
  update 2026-12-12) found no live GPU renderer that retains rasterized
  geometry across frames, so any reuse beyond (1) is likely ours to
  build. Working notes (2026-12-12):
  [research/subgraph-reuse.md](../research/subgraph-reuse.md) has the
  savings model, a measurement plan (stage split, workload
  characterization on representative multi-app content, an ablation in a
  `vello_gpu` fork, Forma and `vello_cpu` baselines) with a decision gate
  before building anything, and the snapping policy: re-placing a
  retained raster is exact only for whole-device-pixel translations, so
  snap to whole pixels and re-rasterize otherwise.
  [research/spinel-like-renderer.md](../research/spinel-like-renderer.md)
  covers what a renderer built for reuse would look like: Spinel's stages
  and composition semantics as shipped; a critique concluding that its
  paths and rasters fit but its single global composition does not
  (proposed instead: damage-only compositions, then per-sub-scene key
  indices combined in one render pass, with translation applied at render
  time); building it by gated hill-climbing from a CPU reference; the
  test plan (resvg corpus, analytic coverage oracle, generated
  reuse-equivalence tests); raster format stability; and the GPU
  programming model (share data layouts, not kernels; plain Metal).
  Status: **Open** — design in M3, measure in M5.

- **OQ-24 — Spinext behind the `Renderer` trait.** How would Spinext
  (design/003, branch `spinext`) connect to Shapeland: handing a Metal
  texture to wgpu, and mapping the scene to rasters and instances?
  Status: **Open** — after design/003's milestones. design/007
  (2026-12-16) takes the first half: a render that leaves its pixels
  in a Metal buffer the renderer owns, with no wait and no copy back.
  Handing that to wgpu or a swapchain, and the scene mapping, stay
  open.
  **Resolved (2026-12-24, D-176)** by design/038: a crate of its own, pixels copied
  first, names issued above the renderers.

- **OQ-25 — Gradients and images in Spinext.** Can gradients be
  specified so that Spinext's three implementations still agree byte for
  byte, or do they need a tolerance? Images raise the same question plus
  two more: how the tile kernel reaches an unbounded set of client
  textures (Metal argument buffers; descriptor indexing and its sampler
  limits on Vulkan, which are tightest for YCbCr samplers), and whether
  filtering is done by hardware samplers (not bit-specified) or by
  texel reads with integer arithmetic in the kernel (byte-exact, and no
  samplers needed). Neither should change rasters, instances or damage;
  both extend the paint evaluated per pixel. Video and protected content
  may be better served by display layers than by the renderer.
  Proposed split for minification: the renderer only filters bilinearly
  (loading each tile's source footprint once, so reads per pixel fall
  well below four), and the caller supplies an image already downscaled
  to within a factor of two, from a cached pyramid. That pyramid is the
  same kind of object as the blur pyramids cached by Flatland's effects
  work (fxr/2025542), so one cache of derived images could serve both.
  Status: **Open**.
  Images are answered by design/024 (D-116), for whole-pixel placement
  and enlargement by powers of two; gradients stay open.
  Gradients: `research/spinext-gradients-findings.md` (2026-12-22) finds
  that every kind can be exact in integers, that nothing approved closes
  a door, and that a linear gradient is a ramp image drawn by the wide
  image item, so the two should be one design. Speed is not measured.
- **OQ-26 — Experimental paint stages in Spinext (lighting, materials).**
  Spinext's stages before compositing produce, per pixel, an ordered
  list of layers with coverage; everything about colour happens after.
  Could some instances be shaded by an experimental stage (per-pixel
  lighting, PBR materials) while others use standard paints, in one
  pass and with coverage still providing the anti-aliasing? The intended
  mechanism is a paint kind dispatched per layer inside the tile kernel,
  as cheap to switch as solid versus gradient versus image, not a
  hand-off to a separate dispatch or render pass. Needs: a
  defined interface for a paint (pixel position, coverage, instance
  parameters, and coverage of other rasters as masks); a way to link
  shader functions into the tile kernel; a tolerance-based test regime,
  since floating-point shading cannot be byte-exact. Fits OQ-10: the
  shadow of a shape on a parallel plane under a point light is the same
  path scaled uniformly and translated by an amount linear in the
  light's position, so moving a light sideways only translates a
  retained shadow raster. Sketch of the extension mechanism: a material
  is a package of one shader function, one plain parameter struct
  (shared Rust and shader layout) and optionally a Rust function for the
  CPU implementations; a renderer is created with a set of materials and
  composes its kernel source from them, generating the dispatch switch
  (Metal compiles shader source at run time, so no fork or rebuild);
  the API takes a paint as (material id, parameter bytes), with typed
  wrappers. "Uniforms" are the parameter struct; "varyings" are affine
  functions of pixel position, passed as coefficients in the parameters,
  since any attribute interpolated linearly over a flat shape is one.
  Tension: lighting inside the renderer boundary
  cannot run on Forma (CLAUDE.md engineering conventions). Status:
  **Open** — not part of design/003.

- **OQ-27 — Damage from changes that move nothing (lights, time,
  external images).** A moving light dirties every tile whose visible
  result depends on it, though no geometry changed; the same holds for
  time-driven materials and for an external image whose content
  updates. Where is that computed? Candidates: (A) in the scene layer,
  conservatively: paints declare which environment inputs they read, and
  a change damages the bounds of every instance reading it, less the
  rectangles covered by opaque occluders above (the occlusion knowledge
  OQ-7 already wants). (B) with feedback from the renderer: while
  compositing a tile the kernel knows which layers were actually
  visible, so it can store one small dependency mask per tile (which
  input classes the tile's result used; hashed bits when there are
  many); the scene layer reads the masks and damages only tiles whose
  mask intersects what changed. (B) is exact per tile and keeps damage
  decided in one place, but adds a query to the consume-hints-only
  renderer trait, needs the mask back on the CPU before the next frame's
  damage is computed, and must not let the renderer skip tiles on its
  own, since blit-forward relies on knowing what was rendered
  (design/002). Start with (A); measure before (B). Status: **Open** —
  not part of design/003.
- **OQ-28 — Blend precision and colour space in Spinext.** SPEC
  section 6 blends premultiplied, sRGB-encoded 8-bit values and rounds
  after every step (R5, R38 to R40). That is what makes `cpu`, `simd`
  and `metal` agree byte for byte, and it matches resvg, but it gives
  up accuracy knowingly: each blend rounds, so integer source-over is
  not associative and a group buffer can change a byte by a level
  (the reason design/005's option C needed care), and nothing is
  blended in linear light (the colour space question is OQ-29). Candidates, cheapest first: (A) keep it;
  (B) stay exact but widen the intermediates (for example 16 bits per
  channel, rounded to 8 once at the end), which removes most rounding
  and costs twice the per-tile stack memory on the GPU; (C) as (B) in
  linear light; (D) floating point in the compositor, compared across
  implementations with a tolerance, which gives up hashed goldens and
  equality tests between implementations. Josh's direction
  (2026-12-13): bring all three implementations up with identical
  bytes, then decide whether to relax. The blend arithmetic is a small,
  separate part of each renderer (R38 to R40 and the per-pixel
  kernels), so changing it later costs three kernels plus regenerated
  fixtures and goldens, not a redesign; S4 should keep the tile stack's
  element type a parameter so (B) stays cheap. Josh's idea
  (2026-12-16), a fifth candidate (E): keep two modes of the composite
  kernel from one source (a compile-time switch of the level type and
  its blend functions), the exact mode staying the tested reference
  and a wide mode (for example float16) checked on each hardware by a
  stored "diff golden", the per-pixel difference from the exact mode,
  so an unexpected change in a hardware implementation shows. This
  keeps (D)'s precision without giving up the equality tests, since
  everything but the blend functions is shared and stays tested
  exactly. Points to settle when revisited: (B)'s 16-bit integer
  intermediates would give the precision and stay byte-identical
  across `cpu`, `simd`, `metal` and hardware, needing no per-hardware
  goldens, so float is needed only for what integers cannot do (range
  above 1, native half arithmetic); float16 has 11 significant bits,
  about 8 steps per 8-bit level, so deep stacks may need float32;
  whether float results are bit-stable across GPUs and OS versions
  with fast math off is not known; a CPU model of the wide mode (the
  model's composite is already generic over the level type) could be
  the reference the GPU must equal, leaving per-hardware goldens as
  the fallback; and how many pixels differ, and by how much, is
  unmeasured (the model can measure it without a GPU). A relaxed mode
  is also where OQ-30's front-to-back order becomes possible. Status:
  **Open** — to revisit after S4, when the three implementations can
  be compared on real scenes.
- **OQ-29 — Which colour space Spinext blends in.** Separate from
  OQ-28's rounding, and the larger departure from physically correct
  output: SPEC section 6 blends sRGB-encoded values directly, with no
  conversion to linear light. That is what resvg does (so the corpus
  comparison depends on it) and what most 2D toolkits do; blending in
  linear light is the physically correct mix and gives visibly
  different results for translucent content, antialiased edges and
  gradients. Flatland has met this: Josh's recollection (2026-12-13,
  unverified) is that Flatland blends the correct way and that Android
  content expects the other. So the choice is partly a compatibility
  one, per client or per content type, not only a quality one.
  Candidates: (A) sRGB-encoded blending everywhere, as now; (B) linear
  light everywhere; (C) a property of the frame or of a group, so
  content that expects either can be composited as it expects. (B) and
  (C) need more than 8 bits per channel in the intermediates to avoid
  banding, which ties this to OQ-28's widening; coverage antialiasing
  also changes appearance with the space. Things to establish first:
  what Flatland and Escher do today and why, and what Android,
  Chromium and Flutter content assume. Status: **Open** — to revisit
  with OQ-28 after S4; not part of design/003.
- **OQ-30 — Compositing order and occlusion in Spinext.** design/006's
  composite walks a tile's keys in painter's order, bottom to top, and
  never stops early. SPEC R41 already allows one exact shortcut:
  skipping everything beneath an opaque instance on the same stack
  level. Compositing front to back and stopping when a pixel or tile
  is opaque, as Josh recalls Spinel doing with blend modes chosen for
  it, rounds differently at 8 bits and so is not byte-identical to
  painter's order; whether the difference is visible ties this to
  OQ-28. To establish first: what Spinel, Forma and Vello do
  (`research/compositing-order.md`), and from S4's report how many
  keys lie beneath opaque content in the test scenes. Findings
  ([research/compositing-order.md](../research/compositing-order.md)):
  Spinel does composite front to back, in fp16 or fp32 with one
  rounding to 8 bits at the end, but its opacity test only skips later
  layers' raster scatter in a tile and was off in svg2spinel; Forma
  and Vello's sparse-strip renderers cull beneath opaque content
  exactly; front-to-back accumulation at 8 bits differs from SPEC on
  about half the pixels of translucent stacks, so the order is worth
  choosing only if OQ-28 widens the intermediates. The note recommends
  the exact per-tile form of R41 after S4 if the count justifies it.
  Status: **Open** — to revisit with OQ-28 after S4 (Josh,
  2026-12-14). design/007 (2026-12-16) builds the exact per-tile form
  of R41 (keys beneath a key that is opaque over its whole tile at the
  root level are skipped); the compositing order itself stays open.

- **OQ-31 — Lessons from mindbrix's Rasterizer; the CPU's share in
  Spinext.** Direction (Josh, 2026-12-16): Spinext leans on the GPU.
  Using every CPU core each frame wins benchmarks but costs the rest
  of the system, so it is not a goal. To come back to, after
  design/007's steps: (a) which of Rasterizer's ideas carry over
  ([research/mindbrix-rasterizer.md](../research/mindbrix-rasterizer.md)):
  solid spans for covered interiors before any per-pixel work, early
  rejection beneath opaque content (design/007 builds the per-tile
  form), deduplicated geometry; (b) several cores for the initial
  creation of paths (flattening and `prepare`), which is CPU work
  that is done anyway, so threads shorten it without adding to the
  total (D-26 is the `simd` renderer's version of this); (c) keeping
  paths in GPU memory and rasterizing them there under a rotation or
  scale, within a range where the error bound of the curve
  approximation still holds, so a transformed path needs no CPU work
  at all. For (c) the choice between flattening on the CPU and
  retaining the segments on the GPU (valid up to the scale they were
  flattened for), and sending curves to the GPU and flattening there
  each frame (no range limit, one more GPU stage, as Vello does), is
  left for then (Josh, 2026-12-16). Proposed by Josh (2026-12-16),
  for the flattening design to settle: relax the SPEC's flattening
  from bit for bit (R19, R47 item 1) to a precision bound, so that a
  renderer may flatten its own way (SIMD, 32-bit floats on the GPU),
  and keep everything from flattened input on bit for bit, tested by
  loading already-flattened paths. That entry exists: every renderer
  takes a `PreparedFill` (segments on the 1/32 pixel grid and a
  rule), and R47 items 2 to 11 are stated from it. To settle there:
  what the relaxed rule still pins (the same path and transform give
  the same segments within one renderer, which R46's "retained or
  rebuilt" needs; curve end points exact, so subpaths close and
  neighbours join; the distance bound; where R21's segment limit is
  detected), and the test of a renderer's own flattener (its
  segments read back, checked against the bound, then fed to `cpu`
  for byte-identical frames). On retaining flattened paths and
  transforming them on the GPU (Josh, 2026-12-16: an option as long
  as the scale has not changed enough to demand reflattening; the
  caching could become sophisticated and pluggable), points for
  that design: one output segment per stored segment, so no count
  and scan for the transform; Wang's segment count grows as the
  square root of the scale, so a path flattened for 4 times the
  scale in use has at most twice the segments, and levels a factor
  of 4 apart cover every scale at that cost; rotation costs
  nothing; it also serves translation by a fraction of a pixel,
  which a retained raster cannot; the CPU no longer sees the
  segments, so each fill's box, piece bound and item table must
  come from per-path figures or from the GPU (design/008 Q3); the
  policy (levels, when to reflatten, eviction) belongs above the
  renderer, in a layer that has the renderer write stage outputs
  into buffers it keeps (D-32). On (b), Josh (2026-12-17): if CPU
  wall-clock time is the long pole of an optimization, not every
  core, but one or two extra threads may be worthwhile; it would
  have to fit the timeline of OQ-32. The persistent key index
  (D-33) is for the same design. Added by Josh (2026-12-17): a goal
  to multithread the CPU flattening; and, at some point, hooks by
  which the enclosing layer (the one that would manage the caching
  of retained stage outputs, D-32) provides a managed work-stealing
  thread pool for flattening to run on, so the renderer owns no
  threads of its own. Whether to try a faster single-thread
  flattener first is open: `spinext_core::prepare` costs about 32
  ns per segment (2.37 ms for Line's 73,709 segments), it is not
  profiled, and its square root is a software routine
  (`float::sqrt`, an integer root of a 106-bit mantissa, two or
  three per curve) where the hardware operation gives the same
  bits; a restructured or 2-lane f64 SIMD flattener would still
  satisfy R19 bit for bit, so only 32-bit or GPU flattening needs
  the relaxed rule above. The stage outputs kept by that layer
  are called intermediates (D-37 item 13; OQ-28's notes use the
  word for the pixel values between blends, so a design that
  needs both says which). Status: **Resolved in part**: the
  square root by D-48; the restructure of `prepare` drafted as
  design/011, held (D-52) and then approved (D-63); the rest by
  design/012 (D-58):
  paths flattened on the CPU at levels and transformed on the GPU
  by an exactly specified integer transform, so byte equality
  from paths is kept and the rule is not relaxed (D-54, D-56);
  no flattening threads; the key index deferred behind a
  measurement. Still open: the SPEC amendment itself (a separate
  decision of Josh's), and each piece's build design.
  **(c) is built** per [design/017](../design/017-spinext-gpu-transform.md)
  (approved, D-89): flattened paths kept in GPU memory per
  power-of-two level and transformed there; (a) and (b) stay open.

- **OQ-32 — Sequencing stage outputs: a timeline.** Raised by Josh
  (2026-12-16) with D-32: should a timeline semaphore, or something
  like it, say when one stage's output is ready to be read by
  another? A timeline is one counter that only rises; each
  submitted piece of GPU work is given the value at which it will
  have completed, a buffer records the value of its last writer
  (ready at) and of its last reader (busy until), and "is it
  ready" is a comparison with the completed value that does not
  block. Points so far: on one serial Metal command queue the GPU
  side needs nothing, since commit order is execution order; what a
  timeline replaces is the CPU side's bookkeeping, which today
  holds lists of command buffers to wait on (`flush_cbs` in
  `spinext-metal`; leaving one push out passed every test until
  step p6b added cases); a query that does not block lets the
  caching layer fall back (a coarser flattening level, a raster
  not yet replaced) instead of waiting; a kernel object is needed
  only across queues, devices or processes (Metal's shared event
  is one; Fuchsia's fences and Vulkan's timeline semaphores are
  the counterparts), which is where a lower-priority queue for new
  paths would come in. To settle: one timeline per queue or per
  renderer; what a failed command buffer does to the values after
  it; whether the toy kernel offers the cross-session form.
  Josh (2026-12-17, reviewing design/012): one timeline per
  renderer for now (D-53). Later it has to be thought through with
  other stages: vector rendering paused for an effect on the pixels
  so far (a blur clipped by a path, or more generally something
  like Liquid Glass), then translucent paths drawn above it. That
  would be a large change, since the number of dispatches is what
  has decided performance so far (see also OQ-28).
  Status: **Resolved in part** by design/012 (D-58): one timeline
  per renderer, ready-at and busy-until per retained buffer, built as
  the first piece of its build order. Still open: a failed command
  buffer's handling in that piece's build design, the cross-session
  form, and effect stages between vector passes.

- **OQ-33 — Tooling for GPU work and unattended runs.** Raised by
  Josh (2026-12-17): optimize our tooling. What S4 ran into, as a
  starting list: (a) no offline Metal compiler on the machine (the
  `metal` and `metallib` tools of Xcode's Metal toolchain; a
  download), so kernels compile only at run time through the
  device, a kernel's compile errors need a GPU run, and "this
  refactoring generates the same code" could not be checked by
  compilation (the shared scan of step s4-f8 was checked by
  comparing token streams and timings instead); (b) [designed: design/009, approved by D-39] timing on a
  machine in use: small and retained frames time bimodally from
  run to run (a row at its value or about 2 to 2.7 times it, old
  binary and new alike,
  [s4f2-reference](../spinext/reports/data/s4f2-reference/README.md)),
  paced frames start on efficiency cores, and a run waits by hand
  for the load to fall after a build; D-35: the harness puts the
  renderer's threads on a production thread profile, never an
  efficiency core; Josh (2026-12-17): should the harness launch a
  windowed app, to get what the system gives the foreground
  application? To try, as variants of one program measured for
  how often rows land in the slow state: the command-line process
  as it is; the same with a latency-critical activity assertion
  and a time-constraint thread; a windowed, frontmost app that
  presents through a Metal layer at the display's rate (which also
  paces frames as a compositor is paced, in place of a sleep). The
  timing runs so far were children of a desktop app's shell, whose
  own foreground state changed during the day and was not
  recorded; beyond that, a harness that controls or at
  least records the machine's state (core, GPU power state, other
  GPU clients) and repeats until rows agree; (c) mutation checks
  are done by hand (copy, edit, run the named tests, compare,
  restore): a tool that applies a mutation, runs, records the
  failing output and restores, with a gate that refuses a kernel
  mutation able to unbound a loop or an index; (d) fault injection:
  no seam can end a command buffer in error or report its status to
  a test, so those paths are checked by reading; (e) the GPU suite
  takes about five minutes and every check of a step reruns all of
  it; a hung kernel costs a case its full 180 s limit; selection by
  the stage a change touches, and a shorter watchdog; Josh
  (2026-12-17) asks how much the suite's size slows development,
  and whether a smaller representative suite while iterating, with
  the full suite at milestone boundaries, is desirable or lets bugs
  through. Measured at `457555c`: the GPU suite's tests take 368 s,
  of which one file (`gpu_render`, the whole pipeline against `cpu`
  on goldens, corpus and sequences) is 234 s and the next two 31 s
  and 29 s; the no-GPU tests of `spinext-metal` and `spinext-core`
  55 s; where `gpu_render`'s time goes (a child process and a
  device per case, kernel compilation, the renders themselves) is
  not measured. Agreed (D-38):
  builders already iterate on the tests they name; keep the full
  suite as the gate on every commit of renderer code, since the
  bugs it exists for are rare-input ones a sample misses; select by
  what a change can reach (no CPU presubmit for a change confined
  to `spinext-metal`), and make the full suite cheaper (profile
  `gpu_render`, share a device across cases while keeping the
  watchdog, compile kernels once); (f) one GPU
  shared by convention (a lock directory made by hand around each
  command); (g) the git configuration opens a GUI on a plain
  `git diff`, so every agent must be told to pass `--no-ext-diff`;
  a wrapper or repository setting would remove the rule; (h) review
  packets, worktrees and prompts are assembled by an agent each
  round; (i) the comparison set for "state of the art" is Vello's
  two renderers only: measuring Rive or mindbrix's Rasterizer here
  needs downloads. Status: **Open**.

## Future directions

- **OQ-10 — 2.5D lighting model.** Diffuse/specular/ambient formulation,
  shadow boundary softness, per-tile shadow optimization. Also the
  cost/benefit question: is the approach competitively performant at all —
  given the UX constraints it imposes (parallel planes, opaque background
  shapes), how many cycles/watts would it actually save versus conventional
  image-based compositing, and is that worth the constraints? Status:
  **Open** — far future; capture ideas as they arise.
- **OQ-11 — Effects taxonomy.** Classify candidate effects (blur, group
  opacity, ...) by locality and sub-composition requirements to find the
  minimal general mechanism. Status: **Open**.
  **Resolved** by design/022 (D-111): four sorts of effect, each with
  its own mechanism.
- **OQ-21 — Self-documenting shapeland.** Track Josh's per-crate
  understanding in a ledger, `private/understanding.md` (private repo,
  per OQ-22/D-7; context vs.
  implementation axes; vibes, updated at review rounds), and use it to aim
  the human-polish budget: throwaway code gets none, elegantly load-bearing
  long-lived code eventually gets documented beautifully. Far end of the
  arc: shapeland documenting *itself* — active essays (Ted Kaehler; cf.
  https://ciechanow.ski/) rendered by shapeland, maybe someday a zoomable
  shapeland-browser interface to the docs. Origin: diary entry 2026-08-18
  (private repo, per OQ-22/D-7). Status:
  **Open** — ledger live; essay ideas parked in M6+.
- **OQ-16 — Text as vector content.** Text is ultimately paths, so it belongs
  in the vector scene graph natively — but how to do so *efficiently*? Glyph
  outline caching vs. re-flattening; how text edits map to small damage rects;
  interaction with the renderer abstraction (Vello has glyph support; what
  does the portable subset assume?). Demo idea: text as a 2.5D shadow caster
  with moving lights and animated text properties (weight/italic first,
  typeface morphing later). Status: **Open**.

## Process / meta

- **OQ-12 — Repo naming.** The directory is `sketchy-rs`; the README says
  `shapeland`. Rename the repo, or treat `shapeland` as the project name
  inside `sketchy-rs`? Status: **Resolved** (2026-08-17, D-6) — the name is
  `shapeland`; GitHub repo to be renamed in place.
- **OQ-22 — Diary privacy: how public should the inner life be?** Josh's
  diary (verbatim reflections) and understanding ledger are live
  instruments pointed inward: publishing them would tax the candor that
  makes them useful, and public→private is irreversible while
  private→public is one push away. Weighed and dismissed: perceived
  weirdness (working-in-public is a genre now, and Josh isn't worried),
  and review-targeting (nobody should treat a self-proclaimed prototype
  as load-bearing). Decision: keep the live instruments private, in the
  `private/` directory — a nested checkout of schwa423/shapeland-private,
  gitignored here. If the methodology is ever worth sharing, publish a
  snapshot essay *about* it rather than the instruments themselves
  (composes with OQ-21's active-essay arc). Status: **Resolved**
  (2026-08-18, D-7).
- **OQ-13 — When to switch to PR-based workflow.** Current workflow is
  direct commits + CI ([D-3](decisions.md), provisional). The strongest
  argument for PRs is parallel multi-agent work (branch isolation + CI
  gating); revisit when that starts. Candidate intermediate step
  (2026-08-18): commit Claude's one-shot implementation of an approved
  design *first*, then review and suggest changes as follow-up commits,
  reifying the collaboration in git history rather than squashing it into
  the staged-review index dance. Known downside: review discipline — when
  review gates the commit it cannot be skipped, but reviewing already-landed
  code relies on willpower, and landed code *feels* done. A branch variant
  would keep both properties (commit the one-shot to a branch immediately,
  merge to master only after review), but that is most of the way to PRs,
  i.e. this question's endpoint. Status: **Open**.
- **OQ-14 — Golden-image testing on CI.** Pixel-exact tests may be
  GPU/driver-sensitive; decide whether goldens run on CI (software rendering?
  vello_cpu?) or locally only. Status: **Resolved** (2026-08-17) — logic
  tests always on CI; GPU tests probe for an adapter and skip loudly;
  goldens generated/verified locally; revisit with vello_cpu if drift
  appears. [design/002](../design/002-rendering-harness.md), approved.
- **OQ-17 — Damage coalescing policy under overflow.** When the inline rect
  list is full: min-area-growth pairwise merge vs. global bbox vs. collapse
  to Full; and what the capacity should be. See
  [design/001](../design/001-damage.md). Theory/practice notes:
  [research/region-representations.md](../research/region-representations.md)
  (count-optimal disjoint partition is poly-time; bounded-count min-waste
  cover is the real objective; tile-bitmask disjointification candidate for
  the disjoint view vello PR #1737 would require). The v1 merge picks the
  candidate minimizing growth (= the pair's exact footprint delta, so
  overlap with the candidate is credited 1:1 — pairwise-optimal); it ignores
  overlap with *other* stored rects, which exact accounting could credit via
  a union-area sweep per candidate at ~CAPACITY× the per-add cost. First
  data: random-workload over-coverage avg ~1.3×, worst ~1.8× (model tests).
  New cost term (2026-12-12): `vello_gpu`'s region render (PR #2162)
  repeats draws per rect, so rect *count* costs GPU time too; the policy
  should favor few rects for that consumer, and it splits overlaps itself,
  so a fine tile-granular disjoint view is the wrong shape to hand it.
  Status: **Open** — measure in M5.
- **OQ-20 — Tracing and profiling toolchain.** Chosen direction
  (2026-08-18): Perfetto as the trace sink — it is the standard for exactly
  our problem shape (frame loops, cross-process timelines) and is what
  Fuchsia's tracing feeds into, so instrumentation habits transfer to the
  port. Plan: a `tracing`-style span/event facade in the crates early
  (cheap to add while code is small; core-portable crates must not grow a
  hard dependency — feature-gated or macro-shimmed), full trace
  *generation* lands with M5's measurement work (wgpu-profiler for GPU
  timestamp spans; its chrome-trace output loads in the Perfetto UI).
  Complements, not competitors: Tracy for live frame profiling during
  development; on macOS, Instruments via os_signpost bridging (our spans
  visible in Metal System Trace) and Xcode's Metal GPU capture for
  shader-level analysis — excellent and usable with wgpu, needs a
  documented workflow rather than code. Verify the current crate landscape
  (tracing-perfetto vs. chrome-JSON export, tracing-oslog, wgpu-profiler
  status) fresh at M5 time, not from memory. Design constraint
  (2026-08-18): traces must be easy for LLMs to parse and query — favor
  stable, meaningful span names and structured args over free-text, and
  lean on Perfetto's trace_processor SQL surface (a natural LLM interface).
  Research item: evaluate what the Perfetto UI's built-in LLM assistant is
  actually good at, and shape our trace vocabulary to play to it. Status:
  **Open** — facade timing flexible; generation scheduled in M5.
  Partly answered by design/021 (approved 2026-12-22, D-104) for the
  Spinext frame loop: an in-house recorder crate with no dependency
  (not `tracing`), Chrome JSON read by the Perfetto UI with a Perfetto
  protobuf writer able to follow, stage and batch slices always
  compiled, the GPU's existing times on the same timeline. Still open
  here: the Shapeland crates, wgpu-profiler, Tracy, os_signpost and
  Instruments, and the trace format on Android and Fuchsia (D-103).
  Update 2026-12-23: the tracer is on `spinext` and passed its replay
  (design/021). Its report is `spinext/reports/tracing.md`: compiled in
  and off it costs nothing we can measure; its cost when on is not yet
  judged. Application blocks have no GPU tracks.
  Tried 2026-12-23 at Josh's suggestion: `xctrace` records Metal System
  Trace and GPU counters from the command line, and exports "Compute
  Occupancy" as text (`spinext/reports/independent-dispatches.md`). Not
  built: a script for it, and the counter as a track in our own trace
  (needs the paired clocks of OQ-48).
  2026-12-23: `spinext/scripts/gpu-occupancy.sh` (D-132) prints how full
  the GPU was for each command buffer and encoder of a run, from Apple's
  counters; dispatches inside one encoder cannot be told apart. A track of
  it in our own traces is still open.
- **OQ-18 — Native damage-render cost validation.** Does the damage-region
  render actually concentrate cost on damaged area, and how large is the
  per-frame fixed cost of whole-scene CPU-side processing? Relates to
  OQ-6's threshold model. See
  [design/002](../design/002-rendering-harness.md). Reframed 2026-12-12:
  upstream's region API (PR #2162) has no strip culling, so the renderer
  confines pixels only; the question becomes how much *caller-side*
  culling recovers (recording only subgraphs that intersect the damage,
  plus `push_clip_rect` so flattening culls outside it, PR #1954), and
  what per-rect draw repetition costs. Measure on upstream `vello_gpu`,
  not the old pin, whose culling won't exist upstream. Status: **Open** —
  instrument in M5.
- **OQ-19 — Renderer damage/retained-scene survey.** How do Vello, Forma,
  Spinel (and Impeller, as a comparative reference) handle retained scenes,
  incremental mutation, partial rendering, and target interop — and is
  Vello's lack of a damage API intrinsic or massage-able (upstream
  advocacy)? Chartered in
  [research/renderer-damage.md](../research/renderer-damage.md). Status:
  **Findings drafted** —
  [research/renderer-damage-findings.md](../research/renderer-damage-findings.md)
  (headline: vello_hybrid PR #1737 is the wished-for damage API; Forma
  heals targets in place and never reports damage outward; advocacy flips
  to supporting #1737). Status: **Resolved** (2026-08-17) — survey
  conclusions folded into [design/002](../design/002-rendering-harness.md),
  approved.

- **OQ-36 — The target's pixel layout: RGBA8 fixed, configurable, or
  BGRA8 by default.** Raised by Josh, 2026-12-17, on design/009:
  rather than swapping red and blue to present, the renderer should
  be able to write the layout the platform takes directly, either
  configurably or by migrating to BGRA as the default; which
  platforms are not happy to receive or composite BGRA? Not coupled
  to the first version of the timing harness, which swaps in its own
  present pass. Notes, from memory and to be checked against each
  platform's documentation before a design relies on them: macOS and
  iOS (`CAMetalLayer`) take BGRA8 and not RGBA8 among the 8-bit
  layouts; Windows (DXGI flip-model swap chains) takes both;
  Wayland's mandatory `wl_shm` formats and the DRM formats every
  driver scans out (XRGB8888, ARGB8888) are BGRA in byte order;
  Android is the exception, where RGBA_8888 is the universal layout
  and BGRA is optional (OpenGL ES has BGRA only by extension);
  Fuchsia's sysmem has both, and which its displays take is Josh's
  to say. So a configurable layout is the portable answer, with the
  platform's own as the default. What it touches: SPEC's definition
  of the target's bytes and the comparison with `cpu` (a protected
  rule's meaning, so Josh's), the last store of composite in each
  renderer (a channel order at the store costs nothing), the
  goldens' byte order or a conversion at the comparison, and how a
  target reaches a drawable at all (`metal` writes a buffer by
  compute; a drawable is a texture), which is D-37 item 3's
  question. Status: **Open**.

- **OQ-34 — Who sets the renderer's thread profile in production.**
  Raised by design/009. **Resolved** by D-40: the embedder; Spinext
  documents its expectation and takes a per-frame deadline.

- **OQ-35 — How Spinext's figures are stated if the GPU's
  performance state explains the slow state.** Raised by design/009:
  macOS has no public way to read or request the state, and a
  lightly loaded compositor may live in the slow one. Best state,
  typical state under real pacing, or both. Status: **Open**, to be
  considered if design/009's experiment (t4) points there (Josh,
  2026-12-17).


- **OQ-37 — Revisiting set-aside performance ideas on other
  hardware.** Raised by Josh (2026-12-17): when Spinext first runs
  on another device (an iPhone, say), ideas discarded or deferred
  on the M1 Max may matter more there, and should be measured
  again. The verdicts so far rest on one machine: what a dispatch
  costs against what a key costs, the fixed cost of place and
  sort, the sort study's rejected techniques and the options not
  taken in design/010 (D-49), threads for flattening, the
  persistent key index's gate (design/012), fast variants under
  D-55. What it asks of the work now: each idea set aside keeps
  the measurement that set it aside in a form the timing harness
  can run again (a block, a comparison), so that a new device is a
  rerun and not a re-investigation. Status: **Open** — when a
  second device is first measured.

- **OQ-38 — Spinext beyond Metal: a Vulkan port, or WebGPU.**
  Raised by Josh (2026-12-17): a Vulkan port will have to be
  thought about (Fuchsia is its destination), and whether WebGPU
  could match the speed without a change of architecture. Points
  to settle then: which of the design's assumptions are Metal's
  (one serial queue with hazard tracking ordering the GPU side,
  kernels compiled from source at start, 64-bit integers in
  kernels, indirect dispatch counts written by earlier kernels,
  shared-memory buffers read by the CPU, the counter sample
  buffers the stage timings use); what each costs elsewhere; and
  what a design decided now should avoid depending on (design/012's
  exact transform is the current case: integer or float, and what
  each needs from a shading language). Josh's framing
  (2026-12-17): WebGPU is a win only if one unified codebase is
  wanted; if two renderers are acceptable, Metal and Vulkan cover
  the platforms. A test to keep returning to: if relaxations
  (D-55's fast variants among them) make Metal faster and WebGPU
  cannot be made as fast, stay with one implementation per
  platform. Whether to keep the path to WebGPU open before
  porting, and how to stage that, is undecided; not an immediate
  concern. Also to look at: sharing kernel source between
  backends through Slang or another intermediate form. Josh
  (2026-12-22, D-103): Android on Vulkan will be an important
  target, so the port is expected, not hypothetical; what that
  asks of work done meanwhile is in D-103. A feasibility study
  (`research/spinext-vulkan-feasibility-findings.md`, 2026-12-22)
  inventories what the kernels need against what the macOS layers
  and Android GPUs provide, and lists staged options. Status:
  **Open** — after design/012's pieces; noted in design/012 where
  a choice bears on it.

- **OQ-39 — An interactive Spinext demo, and benchmark scenes from
  outside.** Raised by Josh (2026-12-17): a simple interactive demo
  app with pan, zoom and rotate (or even a general affine or 3D
  transform), and the Ghostscript Tiger and Paris-30k as scenes
  (neither is in the tree; sources and licences are being looked
  up, a download needs his approval). Points to settle in a short
  design (D-1): built on the timing harness's window (`winit` and a
  `CAMetalLayer`, design/009) or a separate example; an SVG loader
  for benchmark scenes only (strokes converted to filled outlines
  on the CPU, since Spinext fills paths); what each interaction
  costs today (a pan by whole pixels moves instance offsets; a
  zoom, a rotation or a fractional pan prepares every fill again,
  the transform-change frame design/012 means to make cheap), so
  the demo is also that frame kind's measurement; whether limits
  (keys, segments per fill) hold for Paris-30k; and that a 3D
  (projective) transform is not an affine one, so neither today's
  fills nor design/012's levels cover it. Status: **Resolved** by
  design/013 (D-59, D-60); a 3D transform stays a non-goal.
- **OQ-40 — Raster ids provided by the caller of Spinext's
  renderer.** Today the renderer returns each raster's id (SPEC R16,
  `Renderer::rasterize` and `rasterize_all`), so the retention layer
  (design/015) cannot name a miss's raster before its commit and
  hands out a per-frame want that the caller resolves afterwards
  (D-69). Josh's idea, after Flatland's client-provided ids
  (`CreateTransform(transform_id)`): the caller provides the id when
  the raster is created, so the layer sets an id aside at the
  request of a miss and returns it at once, hits and misses alike,
  and the want and its lookup go away. The renderer gets no new
  state: an id not yet created is unknown, as any other, and
  creating one already held is an error. To settle: the amendment
  of R16, the trait and the conformance checks; how the
  ids set aside by several callers of one renderer are kept apart in
  its one global id space (Josh, 2026-12-18: the renderer's id
  space stays global, and each client keeps its own mapping from
  its ids to it, as a Flatland session does); whether the single-fill `rasterize` keeps returning
  an id. design/014's amendment (D-72) left the trait alone, so
  this waits for its own design. Status: **Open**.

- **OQ-41 — Which tile size Spinext's `metal` should use by default.**
  The SPEC allows 4, 8 and 16 with equal pixels (R42 to R46), and a
  stored raster serves all three, so the size is a free choice per
  render. Every timing run uses 16, by default and not by
  measurement. What is known: the only `metal` comparison is
  `spinext/reports/s4-timing.md`'s multi-app rows on a build before
  the sort-pass and timeline work (Glyph, whole surface: 3.2 times
  the keys at 8, command buffer 1,181 µs against 1,346 µs at 16;
  quarter surface 555 µs against 518 µs); `simd` is within 6% across
  sizes and `cpu` shows none (`s3-timing.md`, `s1.md`); Paris at
  2048 × 2048 has 0.67, 2.26 and 8.35 million candidate keys at 16,
  8 and 4 against 2^21 a pass (design/013), so only 16 draws it in
  one pass. Not measured: Tiger and Paris at 8 and 4 on the current
  build; small-damage frames at any size. To settle it: a tile-size
  option on the timing harness's frame blocks and a comparison of 8
  and 4 against 16. Josh, 2026-12-18: not now; try it later if
  nothing easier to gain is left. Status: **Resolved by D-86** (16 stays).

  2026-12-19 (D-83 item 2): Josh approved measuring the three tile
  sizes on the current build; the default stays 16 until the
  figures are in and he decides.

  2026-12-19, measured (`spinext/reports/tile-sizes.md`): on Tiger
  and Paris at 1280 × 800 and 2048 × 2048, whole-surface move, zoom
  and deep-zoom frames, 16 is fastest on 9 of 10 block kinds and at
  most 2.4% behind on the tenth; 8 wins only Paris 1280 × 800 move
  (15% shorter) and loses 43% on the same frame at 2048 × 2048,
  where it needs a second key pass; 4 is slower everywhere, up to
  5.5 times. Not measured: small-damage frames. Proposed to Josh:
  keep 16 as the default.

  2026-12-20: Josh agreed; 16 stays the default (D-86).

- **OQ-42 — Which intermediates of a Spinext frame are worth keeping
  besides rasters and flattened paths.** Raised by Josh, 2026-12-19.
  Kept today: rasters (the retention layer, design/015) and the
  previous frame's pixels outside the damage (SPEC R42 to R44).
  Measured, not yet kept: flattened paths (design/016). Not kept:
  the frame's placement (which raster covers which tile, in paint
  order: the output of placing and sorting), which stays valid
  while only colours or opacities change, and would stay valid under
  a changing image if Spinext had image paint (it has solid colours
  only); and a group's composited pixels (see OQ-23). Not measured:
  how much of a frame with every raster held is the GPU's placing
  and sorting against its compositing, and whether damage already
  bounds the sort. A video in a fixed path would need image paint
  first; with it, each video frame is damage over the path's box and
  no preparation or rasterization. Status: **Open**.

- **OQ-43 — Overlapping a frame's CPU work with its GPU work in
  Spinext.** Raised by design/018 (Draft). In a bench or demo frame
  the command buffer is committed only when the frame's CPU work
  ends, so `frame_wall` is the sum of the two (a Paris 1280 × 800
  zoom frame under the second preparation: about 21 ms of CPU, then
  about 12 ms of GPU). Committing rasterize chains while later fills
  are prepared, or pipelining frames, would amend design/007's rule
  1 (one command buffer a frame) and design/014's staging sets, so
  it needs a design of its own. Measured since
  (`research/spinext-gpu-scaling-findings.md`, sections 1 and 7.2,
  option D1): the rasterize chains are 70% to 77% of a Paris zoom
  frame's GPU time, and the findings recommend that the design after
  them cover this first.
  Status: **Resolved** (2026-12-21) by design/019 (D-95): rasterize
  chains are committed early, at each chain's close and at the end of
  a batch call; overlap with preparation itself is OQ-44.
- **OQ-44 — Overlapping a Spinext frame's preparation with its GPU
  work.** Raised by design/019. Handing misses to the renderer during
  the retention layer's request loop would open the 10 to 30 ms before
  the batch call as overlap window; it changes `spinext-retain`'s
  commit contract and what an abandoned frame leaves. Fills would then
  arrive several times slower than the GPU rasterizes them, so the
  trigger there is a cap on flushes in flight with a minimum size (the
  owner's proposal, design/019 "Alternatives considered"), and with it
  logs that follow GPU timing for every caller. Taken up from design/019
  step f4's report.
- **OQ-45 — Whether Spinext should hold the GPU's performance state.**
  Raised by design/019 and the GPU scaling probe
  (`research/spinext-gpu-scaling-probe/data/flush-scenes-4`): after
  under 5 ms of idle the same GPU work runs 2 to 2.8 times slower, and
  about 10 ms of load restores it. After design/019 the slow start
  still reaches frames with no chain ahead of their passes (move frames
  at a paced cadence, any frame after a pause; the damage-driven
  compositor of `research/app-damage-swapchain.md` idea D). A keep-alive
  load, its power cost and who drives it are not designed; OQ-35 covers
  how such figures are stated.
  For measuring only: Instruments can hold the GPU at a chosen performance
  state while it records (`research/metal-profiling.md`). To try, asked by
  Josh on 2026-12-24: a template saved with that setting, given to
  `xctrace` from a script. Whether the setting is kept in a template and
  obeyed on a Mac is not known.
- **OQ-46 — A judged comparison between two blocks of one build.**
  Raised by design/020. `compare` judges one row across two builds;
  design/020 reads Glyph against Line and Spinext against a baseline
  from per-run paired ratios (`ratios.tsv`) with no rule for when a
  difference is established.
- **OQ-47 — What measures how placed text looks.** Raised by
  design/020. Neither of its two criteria for subpixel phases (relative
  to glyph size, absolute in levels), nor its snapping measure, says
  what an eye accepts in spacing or in slow motion; a glyph pool's
  phase policy and a scroll policy rest on that.

- **OQ-48 — Where a GPU stage's ticks sit in host time.** Raised by
  design/021. `MTLDevice` has `sampleTimestamps:gpuTimestamp:` (bound
  in `objc2-metal`; that it returns a matched pair of host and GPU
  times is from memory). One more `testing` hook would place GPU stage
  slices exactly on the host timeline and test the reading of one tick
  a nanosecond. On Vulkan the counterpart would be calibrated
  timestamps (from memory). Status: **Resolved on Metal** (D-129;
  `spinext/reports/tracing.md`): on this Mac a GPU tick is one
  nanosecond, and paired readings of both clocks moved 800 stages by
  42 ns at most, so the pairing is taken out again and stages are placed by
  counting back from their command buffer's end (D-180). Open for Vulkan, and
  for a Mac whose GPU tick is not a nanosecond.

- **OQ-49 — When a located difference is established.** Raised by
  design/021. `trace-diff` and two sampling profiles report which
  slices or functions differ between two builds, with no rule for when
  such a difference is established, as OQ-46 asks for two blocks of
  one build. `trace-diff` even prints `reproduced` where the judged
  difference is not established (Paris `move`,
  `spinext/reports/tracing.md`). Status: **Open**.

- **OQ-50 — A Vector API for Flatland, gated like the Effects API.**
  Raised by Josh (2026-12-22), who imagines vector content introduced as
  a mix-in protocol behind a `TrustedFlatlandConfig` capability, as the
  Effects API in review is (`research/effects-taxonomy-notes/fuchsia-ca-css.md`
  section 1.5). What are its objects, what do clients retain, and how do
  effects apply to vector content under a transform? Status: **Open**.
  The effects study's options for such an API, for the owner to pick:
  `research/effects-taxonomy-findings.md` sections 1.3 and 6.
  Answered in part by design/022 (D-111), section 7: which tier each
  effect falls in.
- **OQ-51 — An image item in the abstraction and in Spinext:** exact
  or to a tolerance; SPEC R12 and R40; atlases; whether e7 widens it.
  Status: **Resolved** by design/024 (D-116): exact, in integers, at
  whole pixels and enlarged by powers of two. Whether e7 widens it stays
  with that step.
- **OQ-52 — May a closed-form coverage function be a paint,** like a
  gradient? It would give tier 0 back "no target".
- **OQ-53 — A renderer's capabilities:** groups, clips, image item.
  The image item's part is answered by design/024 (D-116).
- **OQ-54 — What an effect's owner may learn:** frame timing against
  kept targets; whether a fallback is reported.
- **OQ-55 — What a per-tile raster's conformance is:** its coverage
  bytes, or a raster value recomputed for the test. **Resolved: its coverage
  bytes, against coverage made from `cpu`'s raster value (design/034 section
  7, D-156).**
- **OQ-56 — A coverage pool in pages under a 128 MiB binding:** page
  size, how the blend selects a binding, what it costs.
  **Resolved (2026-12-24, D-174):** design/037 keeps coverage in chunks of 64 KB in
  up to eight buffers of at most 128 MiB each.
- **OQ-57 — Slots when a frame issues several renders:** design/024
  section 2 proposes one slot a frame, as design/025.
  Status: **Resolved** by design/025 (approved, D-122); the renderer's
  part is built only when a trace or `Blur` shows the wait.
- **OQ-58 — How a pass outside the renderer works on pool images:**
  compute over the buffer, or textures with a copy each way; decided
  with i0's figures, design/022's e1 and e2, and the first tiler run.
- **OQ-59 — Drawing a blur's input small (pinned by Josh, 2026-12-22).**
  design/022's Q7 fell to (A), the full-size render then halved, because
  (B), rasterizing at the working scale, fails the 4/255 bound: up to 21
  where strokes cross and 71 at abutting tiles (D-114). (A) is accepted
  for the first build; drawing small is the obvious optimization, since
  it saves the full-size render, the halving passes and most of the kept
  memory. To try: rendering one or two levels finer than the working
  scale and halving the rest; (B) only for content without crossing or
  abutting edges; a bound judged by eye in place of 4/255.
  Measured 2026-12-23 (`spinext/reports/effects-probe.md`, one Apple
  GPU): (B) is 13% faster on a blur's first frame and 27% on a full
  redraw at sigma 10, slower when only a part changes, and nearly 6
  times slower at sigma 80, so its case is memory more than time.
  Studied 2026-12-23 (`research/spinext-blur-small-input.md`): drawing
  small loses light wherever two shapes share a large texel, and finer
  drawing only lessens that. Proposed in its place: draw at full size and
  store only the sums of 2 × 2 or 4 × 4 pixels, about 3.3 MB in place of
  18.8 for a full-screen blur, with 0 to 4% less time. Status: **Open**;
  a probe with fixed limits is described there; looked at with OQ-67.
- **OQ-61 — Other sources of coverage than paths (Josh, 2026-12-22).**
  The per-tile path (design/023) turns every instance into coverage
  bytes, tile by tile, before a blend that does not ask where they came
  from. Could other generators write them: signed distance fields
  (rounded rects, soft shadows, glows, smooth unions), noise or other
  animated procedural shapes such as an aurora? To settle: evaluated
  into bytes, or in the blend with nothing kept; whether 8 bits are
  enough for wide soft ramps; exactness across backends (square roots,
  floats) or a tolerance; one dispatch a kind, never one an item; a
  distance bound that finds a tile's empty and solid cases cheaply; what
  a raster on the present path would be. Near OQ-26 and OQ-52. Status:
  **Open**.
- **OQ-62 — Relaxing pixel identity gradually (Josh, 2026-12-22).**
  Byte equality between backends may have to give way in places. Josh's
  idea: a budget a scene, stated as a histogram of how many pixels may
  differ by each amount (thousands by 1, but ten by 6), and a budget a
  pipeline part, since some parts can be looser than others: a distance
  field front end might approximate the CPU's for a large gain, while
  everything after it stays deterministic. To settle: the seams where a
  part's output is captured and fed to the exact version of the next
  (coverage bytes are the natural one); what stays exact whatever the
  budget (one backend against itself: kept against redrawn, damage
  against full); whether a count needs a rule on clusters, since ten
  pixels in a row show and ten scattered ones do not; who may raise a
  budget; budgets a GPU family. Near OQ-55, OQ-61 and SPEC section 7.
  Status: **Open**.
  Counted 2026-12-24 (`spinext/reports/pixel-differences.md`): stored exactly,
  the differences float rounding makes take 149 bytes for all 769 goldens; a
  stored histogram compared for equality catches an edge moved by 1/32 pixel
  as nearly always as a hash; as limits, histograms work for rounding and not
  for a change of rule. No second GPU was at hand.
- **OQ-63 — Should a path carry the fact that it has no curves?** Josh,
  2026-12-23, on design/027: if the API lets a path say so, an on-disk
  form can record it, an import can skip work, and the file can be more
  compact (no command kinds to store). It fits D-121's automatic form,
  where flattening finds the same fact: a path could arrive with it, or
  have it found once. To settle in that amendment: where the fact lives
  (the source path, the flattened path, or both), and whether a claim
  from a file is trusted or checked. Status: **Open**; belongs to the
  amendment of design/027 that D-121 asks for.
- **OQ-60 — More staging sets, or a flush shared by a frame's
  renders:** design/025 asks callers to queue all of a frame's fills
  before its first render. Asked only if that rule proves hard to
  keep. Status: **Open**.
- **OQ-64 — Should a frame be able to wait for, or signal, work outside
  the renderer?** Josh, 2026-12-23, on how timelines show in the public
  API. Today a value of the renderer's timeline can be read and waited
  for on the CPU; renders on its one queue need no barrier. Nothing lets
  a frame name an outside value to wait for (a video decoder, another
  process), or hands one out for others' GPU work. Flatland-like
  composition would need both. Status: **Open**; bears on design/026.
- **OQ-65 — Images whose texels somebody else writes.** Josh, 2026-12-23,
  on design/024: an image should not be assumed static; a client may
  render into it again, with another renderer. Three parts. (1) Whether
  an image is opaque can change with what is drawn into it, so the mark
  may belong to each frame's use of it (the paint) rather than to its
  creation (R49 has it at creation today). (2) A frame needs a fence to
  wait for before it reads the image, as Flatland's acquire fence. (3)
  The client needs to know when Spinext is done reading, so that it is
  safe to render into again, as Flatland's release fence. OQ-64 is the
  mechanism of (2) and (3). Blocks nothing now; needed for a product.
  An image another renderer writes is
  usually a texture in the GPU's own layout, often compressed; design/024
  keeps images in a plain buffer, so such an image needs a copy into it or
  a second form of the drawing kernel that reads textures. Before a public API is settled, (1) is the cheap one to change.
  Status: (1) **decided** (D-130: on the paint); (2) and (3) **Open**.
- **OQ-66 — What design/026 leaves open on Vulkan:** storage buffers a
  stage above core's 4, or joined tables; one build or two for devices
  without 64-bit integers in shaders; the sort at widths 16 and 64;
  when the crate shared with `metal` is cut; which Fuchsia drivers a 1.3
  floor excludes; slots and early chains for the path chosen. Status:
  **Open**; taken up with the port.
- **OQ-67 — Blur, looked at again as a whole before a product (Josh,
  2026-12-23).** design/022's rule is kept for now (D-114, D-129). When
  productionizing, every part of the design is open again: the filter
  itself (a Kawase or dual-Kawase chain against the Gaussian), steadiness
  from frame to frame while the radius, the position or the scale moves
  (the working scale m changes in steps, so a jump is possible there),
  the 4/255 bound and who judges it, the memory kept, and drawing the
  input small (OQ-59). Status: **Open**; blocks nothing.
- **OQ-68 — A blend mode that replaces.** Raised by Josh's distinction in
  D-130: REPLACE writes translucent pixels over what is below, which
  "opaque" does not. Uses: a hole punched for a video plane, a layer
  whose alpha a compositor reads. Undecided: what it does at a partly
  covered pixel and under an opacity. Spinext has source-over only (R39).
  Status: **Open**; blocks nothing.
- **OQ-69 — Damage where no pixel changes (Josh, 2026-12-23).** A large
  shape of one colour pans; its interior tiles look the same in both
  frames but count as damage. The fill style decides whether it can be
  avoided: not for a gradient or image that moves with the shape, but yes
  for one placed in screen coordinates, which may be how paints should be
  given anyway, a higher layer tying them to the shape if wanted. (An
  image paint's origin is already in surface coordinates, independent of
  the instance's offset: R50.) What a paint shows can also change in
  place (Josh): an image drawn into again, or a gradient whose stops
  move, keeps its origin and still damages every tile it reaches. So a
  paint's part of the comparison is its content's version as well as its
  place, and the API must say when, and where, an image's content
  changed; that belongs with OQ-65. Counted 2026-12-23
  ([findings](../research/spinext-same-pixels-damage-findings.md)): 38 to
  51% of the damaged tiles of the scroll, drag and fade recordings keep
  their pixels, and comparing what is drawn into a tile finds nearly all;
  89% for a one-colour circle. Worth an estimated 0.1 to 0.2 ms of GPU
  time a frame here, more to a compositor or display that redraws less.
  Parked by Josh the same day (D-133) until something downstream can
  redraw part of the screen (the damage swapchain, or a compositor such as
  Flatland). The part to try first then is the scene layer cutting
  damage by the opaque windows above it, which needs no coverage and
  addresses most of what those recordings could save (inferred, not
  counted). Josh's note for that time: the API may want a *visible region*
  as well, so that a compositor that will clip or cover our output can say
  so. It is not damage: damage says what changed, the region what will be
  seen. A caller can already pass less damage (`Frame::damage`), but what
  is skipped is then stale, and somebody must remember to draw it when it
  is uncovered, for each swapchain image. Status: **Parked**.
- **OQ-70 — HDR and wide colour (Josh, 2026-12-23).** Raised on design/024's
  clamping rule. Three things in the spec assume ordinary range: texels
  and the target hold 8 bits a channel; blending is done on sRGB-encoded
  bytes with no conversion to linear (`SPEC.md`, colour); and a texel's
  colour is clamped to its alpha, where HDR content needs colour above
  the ordinary white. To settle before a public image API: the formats
  accepted, the space blending happens in, and who maps to the display's
  range. Blocks nothing now. Status: **Open**.
- **OQ-71 — When the GPU fails in the middle of a frame.** A command
  buffer that does not complete makes today's renderer panic
  (`spinext-metal`; macOS stopped a test's that way on 2026-12-23,
  "Impacting Interactivity"); the per-tile probe makes every later frame
  an error while a failed batch's shapes are in use. A product needs
  neither. Proposed to Josh, not decided: show the last good frame, make
  the failed work again once, then give the app an error. To design
  before any real use; blocks nothing now. Studied in
  [spinext-gpu-failure.md](../research/spinext-gpu-failure.md)
  (2026-12-23), which proposes: no panic; the display keeps its image;
  everything the GPU wrote is dropped and remade once by a full frame; a
  second failure soon after is the app's error. Status: **Open**, seven
  questions for Josh.
- **OQ-78 — When the demo's stages share levels by default (design/032).**
  The bench's crossing tables stop being comparable with older ones, and
  tests that pin counts change. Status: **Open**; after the merge.
- **OQ-79 — Whether a file may bring flattened paths marked on trust
  (design/032).** Josh's idea that a file knows a path is straight-edged;
  the design leaves room for a lines-only source and trusts no claim.
  Status: **Open**; when a file format is designed. Related: OQ-63.
- **OQ-80 — The cap on shared levels (design/032).** 16 MB is provisional;
  should it follow the view's size? Status: **Open**; blocks nothing.
- **OQ-81 — Feeding the GPU when shapes arrive slower than it rasterizes them
  (design/033).** What is left of OQ-44 once shapes are handed over while the
  frame is laid out: a cap on batches in flight, or a first batch before a full
  one. Status: **Open**; taken up from that step's timing.
- **OQ-82 — Is the first preparation worth tuning any more (design/033)?** It
  draws only the `bench` group, refused shapes and clipped ones today. Status:
  **Open**; blocks nothing.
- **OQ-83 — A tighter bound on the tiles a shape needs (per-tile).** Raised by
  D-140. Shapes the GPU places are given 4 blocks a subpath plus 4 for each 16
  pixels of an upper bound of their outline. About ten lines would tighten it;
  the worst test row reaches 1.31 of today's memory at best
  (`research/spinext-per-tile-open-points.md`, section 2). Later, if the
  exception of D-140 proves to hurt.
  Counted (`spinext/reports/per-tile-pieces-count.md`): on Tiger 2048 with
  a level change, blocks reserved are 7 times those used, 91% of them from
  outline length; the tighter bound brings the reserve to 0.77 of today's,
  not to the 0.715 needed, so Tiger's exception (D-140) stays either way.
  2026-12-24, by the per-tile CPU model: with the count of pieces it can take
  from the finished outline in place of an estimate from the outline's
  length, the memory of all eight affected views would fall, Tiger's at 2048
  from 1.71 to about 0.52 of today's (approximate: requests scaled evenly).
  The price is not known: the outline must be walked on the CPU at its place
  on screen, or counted on the GPU and read back.
  Josh (2026-12-24): why not hand out an index at once and let the GPU store
  under it where the bytes went? Then no size is needed when the memory is
  reserved. Studied in `spinext/steps/ra1.md`.
  Further (Josh): the GPU takes the next fixed-size chunk itself, and the
  stored place is a chunk number and an offset in it. Worst case in bytes:
  Paris at 2048 reserves about 441 MB and uses about 133 MB. The same table
  of chunks might answer OQ-56.
  **Resolved in part (2026-12-24, D-174):** design/037. The bound itself stays; what
  it costs is only spare chunks. The rest is OQ-107.
  When the chunks run out in the middle of a frame (Josh): drop the frame and
  do it again with a larger allowance, so that it shows only as a hitch, which
  the app and the system should have avoided; ideally the accounting names the
  client that passed too much work.
  Studied (`research/spinext-gpu-allocation.md`): chunks of 64 KB, stocked by
  the CPU's bound, never miss and never copy to grow; Tiger's worst zoom frame
  falls from 117 to 89 MB, Paris' from 541 to 349. Stocked by need, 31 and
  220 MB, with 7 misses in 1,102 logged frames. design/037 is being drafted.
- **OQ-84 — Coverage in fewer bytes (per-tile).** Raised by D-140, studied in
  `research/spinext-coverage-storage-findings.md`: keep only the 4 x 4 cells
  of a tile that an edge can touch. Exact, perhaps a quarter to half fewer
  bytes on Paris (not counted), no time gained on the M1 Max; it matters on a
  phone. Later: a CPU-only count decides whether a probe is worth it.
- **OQ-85 — Dither and noise.** Raised by D-143: which dither, if any, for soft
  gradients, shadows and blurs, that stays exact between renderers, does not
  crawl when content moves, and survives opacity and soft edges.
  `research/spinext-dither.md`; findings: `research/spinext-dither-findings.md`
  (blue noise from a 4 KB table at the paint, tied to the paint, first).
- **OQ-86 — A queue of images for each layer.** Raised by D-147. Fuchsia's
  display coordinator keeps, for each layer, the images waiting with their
  fences and takes the newest ready one. There a ready image passes earlier
  ones that are not ready, which are dropped (`waiting-image-list.cc`,
  `PopNewestReadyImage`): design/028's option (b) of question 2, a layer at a
  time. Where such a queue lives here (the
  layer above the renderer, or a higher API), and how a content that must
  change together with others (a resize) is kept in step, is open.
- **OQ-87 — Who makes reduced copies of an image** (design/029, D-143): the
  application, a higher-level API with copies made when needed, or some day
  the renderer.
- **OQ-88 — Which further paint kinds come first** (design/029): sweep, and
  the others left out.
- **OQ-89 — Working on only the part of a large outline in view.** Raised by
  the owner (2026-12-24): cut an outline before it is flattened. Studied in
  `research/spinext-outline-chunks-findings.md`: exact when each run of curves
  out of view is replaced by the straight line between its ends (6,000 random
  cases, no difference); survives zoom and rotation; matters for one outline
  far larger than the view (a coast, a long road), hardly for the scenes held
  today. It would feed the grid of pieces (D-142) in place of an index. Counted
  (`spinext/reports/outline-chunks-count.md`): Paris zoomed far in walks 95 to
  96% fewer segments (about 1.2 ms, computed), other views little; the coast
  at 16 and 256 times walks at most 1.2 times what is in view. At 4,096 times
  the rule's wording leaves the verdict open (about 50 segments are in view).
  Open: whether to write the design, first step the demo's clipper.
  Josh (2026-12-24): a made-up coastline is contrived, since a map
  application would load tiles for its level of detail already; whether it is
  worth it depends on the added complexity and the fixed cost for scenes that
  do not use it, though the saving on Paris's deep zoom is not nothing. The
  count says that saving (computed, about 1.2 of 7.6 ms) comes from dropping
  whole small closed pieces out of view, not from cutting long outlines. So
  the smaller candidate is a box for each closed piece of a large shape, with
  no straight lines standing in: a closed piece wholly out of view adds
  nothing to any pixel in view. Not designed; the fixed cost is to be stated.
- **OQ-90 — The side-scroller with gradients.** Once gradients exist, a
  version of the `meadow` scene that uses them, beside the plain one: for the
  look, and because covered tiles then no longer hold one plain colour, so the
  shortcut for those (probe `cov0`) misses them. A gradient that runs straight
  down the screen keeps its pixels under a sideways pan; its map then has
  A = 0 and D = 0, so comparing the map's integers would show it. That matters
  once something downstream can redraw part of the screen (OQ on damage).
  (Josh, 2026-12-24)
  A more general test than "vertical" (Josh suspected one): with the map
  restated about a fixed point of the screen, a tile's paint is unchanged
  when those integers and the source are the same as last frame's. That
  covers moves along the gradient's lines of equal colour in any direction,
  and paints fixed to the screen; a tile wholly beyond an end stop is one
  colour whatever the map does. Kept for the damage work.
- **OQ-91 — A gradient's idea for more than colour.** Josh would like the
  notion of a gradient (not necessarily the fast implementation) to be able to
  feed varying inputs to physically based materials: roughness, height,
  a normal. Part of OQ-26. A map gives a position from a pixel; what is read
  there need not be a colour. To settle with OQ-26: how a material names
  several such inputs, their formats, and that shading stays outside the
  renderer boundary. (2026-12-24)
- **OQ-92 — The rare slow frame of a long pan.** When the view leaves the
  prepared area, the demo looks at every shape again to find that nearly none
  has changed: 16 ms on Paris at 1280 x 800 against 4, with any renderer; a
  zoomed-in pan also prepares what comes into view, not measured
  (`research/spinext-pan-hitch.md`). The study's pick, keep each shape's
  result and test only what enters or leaves, is about 200 to 250 lines and
  mends the demo's own scene code; the part any client would gain from, a
  commit of the retained layer that keeps shapes not asked for again, is worth
  2.5 to 2.9 ms of it. First a trace of that frame and a figure for the
  zoomed-in pan, at a quiet gate. (Josh asked for the cause, 2026-12-24)
- **OQ-93 — Per-tile's first frames:** what pool growth costs in time, and whether a first size taken
  from the scene avoids it.
- **OQ-95 — Measured time on Vulkan:** which devices give it, at what delay, and what is reported without it.
- **OQ-96 — Which effect goes first under a limit:** the front-most served first, or an order the caller names.
- **OQ-97 — The device refuses an allocation:** today a panic in the renderer; an error, and what is on screen then, is a renderer design.
- **OQ-98 — Blurs in batches:** blurs of one nesting depth in one pass and their inputs in one render, as shadows are, so that passes stop growing with the number of nodes.
- **OQ-99 — Can a false "opaque" show what should stay hidden?** Spinext reads
  such an image as opaque, so nothing beneath shows. A renderer that skips
  what lies beneath on the word of the mark, but then blends, could show old
  or foreign pixels. Matters once clients that do not trust each other share a
  surface. (Josh, 2026-12-24, D-154)
- **OQ-100 — More use of the GPU's shared (threadgroup) memory in per-tile:**
  its sort reserves 16 KB a tile and the deepest tile seen needs 1.3. (a) A
  smaller sort for short lists, so that more tiles might run at once; (b) sort
  and blend in one dispatch, the list never written out; (c) a tile's paint
  rows or gradient stops loaded once for its 256 pixels (the *rows* and
  *stops* forms of the design/029 probe time this on today's path); (d) keys
  hidden under an opaque tile dropped before the sort. Limits: it lives only
  within one dispatch, and on Arm GPUs it is advised to be small. To probe
  once per-tile's drawing stage exists (after design/034's t3). (Josh,
  2026-12-24)
- **OQ-101 — Images: sending only what changed** (Josh, 2026-12-24). A
  caller that changes part of an image sends the changed rectangles only, for
  the copy into the renderer's memory and for the damage on the display
  alike; today it sends all texels and the image's whole place is damaged.
  Goes with design/028's step o4.
- **OQ-102 — An image's use, stated by the caller** (Josh, 2026-12-24). Should
  a caller say when it makes an image whether its texels will change? One that
  never changes (an emoji, an icon) could go into a shared atlas; one that
  does, or a video, has memory of its own. Proposed form: the caller states
  the use (fixed, or rewritable) and the renderer picks the place, so that no
  renderer's atlas shows in the interface; rewriting a fixed image is an
  error. Images from outside (design/028) are a third use. Today every image
  is rewritable, and the Vello renderer gives each a texture of its own.
- **OQ-103 — A better outside judge than resvg's pixels** (2026-12-24). The
  corpus check compares with resvg within a tolerance; ours is often the closer
  of the two to the exact shape, so an image can fail for resvg's error. (a)
  Judge edges against the exact area, and keep resvg for what the exact area
  cannot tell: that a file was read, stroked, filled and stacked as others
  read it. (b) The inner corners of the corpus files' 1-pixel frame, where we
  give 255 and the exact value is 191. Cause (known since the corpus study of
  2026-12-12): kurbo's stroke outline overlaps itself at every inner join, and
  R32 sums the overlap inside a pixel before it clamps. Josh, 2026-12-24: this
  is the important one; design/036 is drafted. (D-162)
- **OQ-104 — Shapes that overlap themselves** (2026-12-24, design/036). Fonts
  with overlapping contours, strokes that cross themselves, authors' fills:
  remove overlaps once per glyph, sample such shapes only, or accept it?
  Decided with Shapeland's text design.
- **OQ-105 — A standard stroker of our own** (2026-12-24, D-163). High quality
  and good speed, outside the renderer. Which method for offset curves, joins
  and caps; its error bound; edges made per stroke; what is kept when only the
  zoom or the width changes; CPU, threads or GPU; which crate. Later, not now:
  dashes, a width that varies along the stroke, a brush that follows a curve,
  hairlines (perhaps in the renderer). Charter:
  `research/stroking-charter.md`.
  Studied 2026-12-24 (`research/stroking-findings.md`): lines emitted directly
  at a level's tolerance, no curve fit; a width-free part kept per path; six
  questions for Josh, none answered. Probe P1 (edges, time, error against
  kurbo) comes before a design.
  Counted since (`spinext/reports/curve-lines-count.md`, second round): two ways
  of uneven steps that never passed the tolerance on our sets. By the rule set
  beforehand the pieces of equal steps (P) stay, and the longest safe step (G)
  misses by 0.2 points; the agent that counted would still take G on a CPU: 17 to
  19% fewer stroke edges, about a third more time, and P is fragile on tiny
  control legs. The bound for strokes is a sketch and one corpus stroke broke it
  in one form of G. For Josh, with the design.
  **Parked (D-194)**, with what would bring it back.
- **OQ-106 — Chunks held by shapes of mixed age (per-tile).** Raised by
  design/037 (draft): while typing or scrolling, a chunk stays taken as long as
  one shape in it lives. Counted: with chunks freed shape by shape (D-173), 39 to
  49 MB stay held after Paris's pans, about 1 on the Tiger. Josh's idea for the
  rest: move live blocks out of nearly empty chunks a little at a time while idle
  (perhaps for imported pictures too). To settle: what counts as idle, what the
  extra GPU work costs a phone's battery, and whether to copy the blocks or make
  the shapes again.
  The size of a chunk belongs here too (D-177): 16 KB would halve what Paris's
  pan at 2048 wastes (49 to 25 MB), at four times the chunks. To be timed on the
  GPU once design/034's step t3 draws whole frames.
- **OQ-107 — Coverage memory by need (per-tile).** design/037's part B
  (draft): stock what recent frames used; on a miss drop the frame, redo it
  with the exact need, and name the client (Josh, OQ-83). Built only if a
  memory row asks for it.
- **OQ-108** The GPU step that moves and turns outlines (`flat.metal`, design/017) uses
  64-bit integers and 256 threads a group; design/034 keeps both out of per-tile's kernels
  for phones. Per-tile's step t5 uses it as it is. A Vulkan or Android port needs its own
  form: decide with design/026.
- **OQ-109** Per-tile's pool in several buffers costs 4 to 10% of making coverage and 6.5
  to 8% of the blend on Paris, all of it the choice of a buffer in the kernel
  (`spinext/reports/data/chain-times/`). The Mac uses one buffer. A phone that limits a
  buffer to 128 MB needs a cheaper choice (a table of buffer addresses, a chain that writes
  to one buffer only) or pays: decide with the port.
- **OQ-110** Starting frame 2's coverage on the GPU while frame 1 still draws into the
  target, with a barrier only before frame 2's own drawing (Josh, 2026-12-25). Today
  Metal's tracking runs the two frames one after the other, since making coverage writes
  the pool and the slot words that frame 1 reads: it needs ranges known to be apart, and
  barriers of our own in place of the tracking. Steps side by side saved 8% in one probe
  (`research/spinext-overlap.md` has the bounds within a frame). No use case asks for it
  yet; the likeliest is a zoom that makes much new coverage while the GPU is the limit.
  **To be looked at again after per-tile lands**, with the steps side by side within a
  frame (D-181).
- **OQ-111** Shapeland's frame timing: a render thread, a display link and a scheduler of
  its own (design/039). Until then a late frame is not noticed.
- **OQ-112** Should Spinext's CPU renderers use design/039's copy as well, in place of
  wgpu's upload (design/039)?
- **OQ-113** Per-tile's coverage pool as one large address range whose pages get memory
  only when needed, in place of copying into a larger buffer (Josh, 2026-12-25). Metal has
  it: a placement sparse buffer (`newBufferWithLength:options:placementSparsePageSize:`,
  macOS 26), pages of 16, 64 or 256 KB, so a page can be a chunk; this Mac says it supports
  it (`supportsPlacementSparse`, macOS 26.4) and made one of 1 GiB with 0 bytes behind it.
  The shader stays the one-buffer form. Not known: the time to map and unmap, how a mapping
  made on Metal 4's queue is ordered against our queue, whether an ordinary command buffer
  may use such a buffer, and which phones have Vulkan's counterpart. A probe, after the
  joined per-tile build is tested.
  Studied (`research/spinext-metal4.md`): keep our queue, add one Metal 4 queue that only
  maps; memory goes back by the heap we map from, not by the page. Its probe (p1 to p8)
  runs after per-tile's comparison; its five questions are for Josh then.
- **OQ-114** A shorter start for per-tile (Josh, 2026-12-25): compile piece by piece, or
  save compiled kernels to disk (Metal: `MTLBinaryArchive`, macOS 11; Vulkan: a pipeline
  cache). First measure whether macOS keeps them for a new process.
- **OQ-115** Upper bounds under memory pressure (Josh, 2026-12-25): a batch reserves the
  most it could need (about 7 times the real size for Tiger), so near the limit a batch
  that would fit is refused or waits. Ways: tighter bounds, smaller batches, or a counting
  pass first and the room taken once the count is known.
- **OQ-116** A model of an application (Josh, 2026-12-25). What an application sees of a
  limit or a failure depends on it. Josh's case: room for two frosted panels of a size and
  three applications that each ask for one. Today the two in front get theirs and the one
  behind is told that there is no room, though it did nothing wrong. Focus, a share for each,
  or the shell's choice? Applications will rarely handle a refusal themselves, so what
  Shapeland passes on, and what it does by itself, matters more than the renderer's error.
  Also what an application sees after a GPU failure (D-186).
- **OQ-117** One way to allow small pixel differences in tests (Josh, 2026-12-25). Several
  exist: against `resvg`, against Vello, the effects' tests, the cards' timing check, each
  with an allowance of its own. D-158 has the shape: compare a stage that may differ right
  after it, then demand equality of all that follows. For the cards: compare the shadows'
  and the blur's images within a level, draw both renderers from the same images, and ask
  for equal frames.
  Measured 2026-12-25: `cpu` takes 0 to 8% of the five longest GPU suites, so `simd` in its
  place would save under 2% of the full check; the reference stays `cpu`
  (`spinext/reports/test-reference.md`, branch `spinext-tst`). The cards' check now bounds
  each pixel.
- **OQ-118** Blurs and soft shadows beneath frosted glass are cut at the screen's edge, so
  the glass is slightly off where one of them crosses it. Later (Josh, 2026-12-25): render
  their images past the edge as well, by the glass's reach.
- **OQ-119** The GPU image pool by lifetime (Josh, 2026-12-25). Images that apps make live
  long; those of effects come and go as panels move and change size, and share one first-fit
  pool with them, which can fragment. A blur's in-between steps are out of it already (one
  scratch buffer, used again by each blur). Pick: one buffer with a zone for each lifetime,
  app images from one end and effects' from the other, so that the kernels still see one
  buffer; with a sparse buffer (after the Metal 4 probe) each zone gets address space of its
  own and growth copies nothing. Also: a blur's full-size input need not be kept while all
  of it changes every frame. First count the gaps on the frosted glass scene.
- **OQ-120** Textures for a blur's in-between steps (Josh, 2026-12-25). For images drawn by the
  renderer a plain buffer was as fast as a private texture on an M1 Max
  (`spinext/reports/image-probe.md`, within 1.5%). A blur reads many neighbours in two
  directions, which is what a texture's layout and its sampler are for, and nobody timed it:
  today `effects.metal` reads half floats from a buffer one by one. The steps share one
  reused scratch, so a texture there costs no fitting into gaps; and a blur may already differ
  by a level between CPU and GPU, so a sampler's weights are allowed. Probe: the same blur both
  ways, throwaway, after per-tile's comparison; again on the first Vulkan device. Bandwidth is
  the other reason (Josh): only a texture can be compressed without loss by the driver, and a
  buffer never is. That concerns the render target and large kept images most, and phones more
  than this Mac. By Arm's guide compression on Mali is lost where compute writes an image, so
  there it would also ask for the pass to be a render pass.
  **The window image (Josh):** the copy into it is a render pass, which leaves the driver free
  to compress it, and the display reads it at each refresh. `composite` drawing straight into
  it saves the copy but writes from compute, which may cost that compression; so the option of
  design/039's section 8 may gain nothing. The probe times both; GPU time does not show what
  the display reads, so it also needs a figure for bandwidth or power, or says that it is
  missing.
- **OQ-121** Who knows the zoom level of a stroke? The stroker makes lines for one level
  (D-193), which cuts across the layers' borders (Josh has doubts). Where it stands: the
  retention layer already picks the level and hands it to whoever makes a missing shape
  (`Flats::request_flat_checked(id, |level| ...)`), so an application need only give the
  centre line and the style, as it gives a path today. Not a question of numbers: decide it in
  the stroker's design by writing the same small caller both ways (lines at a level behind
  the retention layer; curves good for a range of zoom) and comparing what the caller must
  know, what it can get wrong, and what breaks without the retention layer. Looked at again
  when the first caller other than our demo draws strokes. **Rests with the stroker (D-194).**
- **OQ-122** Who sets the limit of kept shapes (D-196), and in what bytes? Pick: a setting of the
  retention layer, given by whoever makes it (Shapeland for one renderer, a program without
  Shapeland for itself), not an interface of Spinext. Shapeland may share it out among
  applications (OQ-116). To settle in the design: under per-tile a chunk is free only once
  every shape in it is gone (D-174), so dropping one old shape may give nothing back; the
  layer needs from Spinext what is really in use, not only the sum of its shapes, and long-kept
  shapes may want chunks of their own.
