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
  [background.md](background.md)). Likely needs per-image validity + damage
  history. Status: **Open** — address in the M1 (rendering harness) design doc.
- **OQ-6 — Full-render threshold heuristic.** At what damage coverage (and
  overlap profile) is regenerating the frame cheaper than fixup-blits?
  Related: merging/decimating overlapping damage rects to avoid re-blitting
  the same pixels. Status: **Open** — needs measurement infrastructure first.
- **OQ-7 — Explicit vs. derived damage.** Are damage rects explicit API, or
  derived (e.g. cached path bounds + transform/clip propagation)? Interacts
  with the culling goal: seldom-changing properties should enable cheap
  conservative culling of fully-clipped subtrees. Status: **Open**.
- **OQ-8 — Vello effects/layers status.** What is the current state and
  timeline of Vello's blur/filter/layer support, and how would Vello
  materialize a subtree for a node-attached effect? Needs fresh research
  (web), not training-data recall. Also: status of vello_cpu / hybrid
  renderers as they bear on testing without a GPU. Status: **Open — research
  task**.
- **OQ-9 — Double vs. triple buffering.** Does presentation timing on macOS
  force a third image, and how does that interact with the damage-history
  scheme? Status: **Open** — expect M1 to answer.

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
  inside `sketchy-rs`? Status: **Open** (user call).
- **OQ-13 — When to switch to PR-based workflow.** Current workflow is
  direct commits + CI ([D-3](decisions.md), provisional). The strongest
  argument for PRs is parallel multi-agent work (branch isolation + CI
  gating); revisit when that starts. Status: **Open**.
- **OQ-14 — Golden-image testing on CI.** Pixel-exact tests may be
  GPU/driver-sensitive; decide whether goldens run on CI (software rendering?
  vello_cpu?) or locally only. Status: **Open** — decide during M1.
