# 002 — Rendering harness (M1)
Status: Approved (2026-08-17); implemented in M1
Answers: OQ-9, OQ-14 · Depends on: 001

> **Upstream update (2026-12-12).** The PR stack this design vendors was
> closed unmerged and superseded. `vello_hybrid` is now `vello_gpu`,
> upstream's main GPU renderer; the damage-region API is now PR #2162,
> still open, and it **drops #1737's strip culling**, so a region render
> confines pixels but not work. The pinned M1 build is unaffected. Where
> this doc credits the renderer with culling, read it as caller-side
> culling we must provide. Details:
> [the survey's update section](../research/renderer-damage-findings.md),
> OQ-18 and OQ-23.

## Context

First implementation track per D-4: prove the blit/damage double-buffer
scheme end-to-end with *hardcoded* damage, and build the pixel-test tooling
(`PixelsMatch`) everything later leans on. Scene graph, real damage
computation, and perf tuning are explicitly out of scope (M3/M5).

## Goals / Non-goals

**Goals:** a windowed macOS demo animating simple shapes with known dirty
rects; a headless harness running the same frame loop offscreen; the
blit-identity invariant checked in tests and (optionally) at runtime;
golden-image plumbing.

**Non-goals:** Shapeland API, damage derivation, threshold heuristics,
effects, text.

## Design

### Stack and crates

- **winit** (window + event loop), **wgpu** (device/queue/surface), and
  **vello_hybrid** (vector rendering) — consumed as a *vendored git
  dependency*: a fork branch with the damage-rects PR
  ([#1737](https://github.com/linebender/vello/pull/1737), plus companions
  #1783/#1786 as needed) merged, pinned to a commit for reproducibility
  (CI included) and rebased as upstream evolves. Mechanically this is a
  standard Cargo git dependency / `[patch]`; the costs we accept are PR
  churn before it lands and hybrid's still-maturing feature surface —
  fine for M1's simple shapes, and the fallback mode below means we're
  never blocked. First implementation step: validate that the PR stack
  applies cleanly and hybrid covers M1's needs on wgpu/Metal.
- Workspace crates:
  - `damage` — per design 001.
  - `render` — owns all Vello/wgpu types behind a narrow trait (CLAUDE.md
    rule), roughly:
    `fn render(&mut self, scene: &Scene, target: &Target, damage: &Damage)`.
    v1 makes no promise this trait is final; it exists to keep Vello types
    from leaking, not to be the forever abstraction.
  - `frameloop` — the double-buffer/blit/history state machine, generic over
    a small `BlitTarget`-ish trait so its logic is testable without a GPU
    and portable (uses `damage`, knows nothing of Vello).
  - `harness` (bin) — winit shell wiring the above to a real window.

### Image strategy: own the double buffer *(answers OQ-9)*

The A/B images are **our own persistent wgpu textures**
(`RENDER_ATTACHMENT | COPY_SRC | COPY_DST`), not surface textures. Each
frame ends by copying `current` to the freshly acquired surface texture and
presenting.

Rationale: wgpu/Metal surface textures are ephemeral — they cannot be
retained across frames or read back reliably, and their reuse order (their
"age") is opaque to us. Owning A/B makes image ages fully deterministic, so
the 001 history model works exactly as specified, decoupled from actual
swapchain depth. Double buffering therefore suffices for v1; the price is
one full-screen texture copy per frame (cheap, and measurable — it goes in
the perf counters).

**Honesty note:** with owned textures, a *single* accumulation texture would
be simpler and strictly sufficient on macOS — no blit-forward needed at all.
We keep the A/B model deliberately, because the thing being prototyped is
the real-world constraint (display swapchains handing you stale buffers)
that the Fuchsia port will face. The copy-to-surface step is the macOS shim;
the A/B + history machinery is the payload.

**The macOS model underneath, for reference:** a `CAMetalLayer` hands out
drawables from a small opaque pool (2–3). The drawable's texture is the very
surface the system compositor consumes — zero-copy, *not*
bring-your-own-buffer-plus-copy — but the pool exposes nothing useful to us:
no `EGL_KHR_buffer_age` equivalent, no promise about which drawable comes
back next or what its prior contents are, and by default
(`framebufferOnly = true`) the texture cannot even be read or copied from.
wgpu inherits all of this through `Surface::get_current_texture()`, which is
why owning A/B is the only way to get deterministic ages on this stack.

### Frame loop

Terminology per 001: frame-relative names (`current`, `one_ago`) in prose
and variable names, ages in the bookkeeping math — they're two spellings of
the same fact (`one_ago` ⇔ age 1).

1. Advance: A/B swap roles (`current` ↔ `one_ago`); ages tick per 001.
2. `blit_damage = history.damage_to_reuse(current.age)`.
3. Encode: copy `blit_damage` rects (clamped) `one_ago → current`.
4. *Invariant (debug/test):* `PixelsMatch(current, one_ago)` — `current` is
   now pixel-identical to the previous frame. *(Steps 3–4 form the
   blit-forward stage — deliberately factored as one replaceable seam in
   `frameloop`; a self-healing renderer port replaces the stage wholesale.
   See "Where damage comes from" and Portability notes.)*
5. Vector-render this frame's damage into `current` (below). In M1 that
   damage is scripted by the demo; where it comes from later is the
   architecture fork below ("Where damage comes from").
6. `history.record(frame_damage)`; copy `current → surface`; present.

The demo scene: a few animated shapes (bouncing rects/circles) whose motion
is scripted so each frame's damage rects are known a priori — plus a
keyboard toggle to force a `Full` frame, exercising the OQ-5 fix live.

### Rendering only the damage *(the renderer-shaped part)*

The vendored renderer's damage-rects API (#1737) takes a render config
carrying a list of **pairwise-disjoint** scissor rects, with pre-GPU strip
culling and byte-exactness as a stated upstream invariant (details in the
[renderer survey](../research/renderer-damage-findings.md)). Two modes:

1. **Native damage list — the M1 default.** One render pass per frame
   taking `Damage`'s disjoint view (001). Render cost concentrates on
   damaged area — the meaningful near-optimality this project is for, with
   no workaround machinery.
2. **Full-size offscreen render + per-rect copies — fallback and oracle.**
   Render the whole scene once offscreen; copy only the damage rects into
   `current`. No render-side saving (the whole frame rasterizes), but
   trivially correct and renderer-agnostic. (Flutter's Impeller ships this
   shape in production — "full-size" meaning the offscreen texture matches
   the target's dimensions so coordinates need no offset math; Impeller
   additionally scissors rendering to the damage region, which a
   damage-less backend cannot.) Copying rects rather than everything is
   deliberate: `current` was just blit-forwarded, so the result matches a
   fresh full render *only if the claimed damage rects were correct* —
   which is what makes this mode the oracle. Kept as the fallback for any
   backend without native damage support; both modes must produce
   byte-identical pixels.

Residual structural cost, worth naming: even with #1737, CPU-side scene
processing repeats every frame — cross-frame reuse of the binned/strip
representation is the deeper upstream conversation. Our posture is to
*support and help land* the #1737 stack rather than propose anew, with one
genuinely new ask worth filing: a render origin/offset parameter (a
maintainer has already called it issue-worthy).

### Where damage comes from — above or inside the renderer?

M1 hardcodes damage. Beyond M1 there are two architectures:

- **Derived above the renderer** (our default plan, M3): the scene graph
  retains its own state, diffs on mutation (old bounds ∪ new bounds,
  transformed and clipped), and hands rects down. Renderer-agnostic — works
  with a renderer as immediate-mode as Vello is today.
- **Derived inside the renderer**: a renderer with a retained scene diffs on
  mutation itself and either reports damage out or simply repaints
  incrementally — Forma's per-tile diffing is exactly this shape.

Characterized concretely (per the
[renderer survey](../research/renderer-damage-findings.md)):

- **Consume-hints** (Vello family): the frame loop owns blit-forward and
  hands the backend a damage list (disjoint view where required).
- **Derives-own-damage** (Forma): the backend keeps a persistent
  per-target tile cache and **heals the target in place** — it requires
  preserved target contents, *subsumes blit-forward entirely*, and
  **never reports damage outward** (Forma's render returns nothing).

**Decision: seam, not mode.** The v1 `render` trait is consume-hints only —
matching every backend we actually run in-tree — and `frameloop` factors
blit-forward-plus-invariant into a single replaceable stage (the seam).
No mode enum, no dead branches, no doubled test matrix for a backend we
never exercise: untested generality is decoration. A self-healing renderer
is a *port adaptation through the seam*, specified in Portability notes.
If a second in-tree backend ever materializes, promoting the seam to a
declared mode is mechanical — the seam is the design work, and it is kept
either way.

Two facts hold regardless of mode. First, scene-side damage tracking is
**unconditional**: even a diffing backend emits nothing usable for
present-damage hints or blit bookkeeping, so the scene graph tracks damage
always, and only pixel *application* is ever delegated. Second, the trait
contract is "the backend leaves the target containing the result," not
"the backend renders into the target" — Spinel, for instance, renders into
its own internal storage and stores out to your image.

### Blit execution and image ownership

`damage` (001) decides *what* to copy; execution is plain wgpu
`copy_texture_to_texture` recorded into the frame's command encoder —
GPU-side (a Metal blit encoder underneath), so no separate Vulkan-level blit
library is needed on this stack. There is also no image import/export
problem here: everything shares one wgpu `Device`; the A/B textures are
created and owned by the `render` crate (freed by RAII drop, after queue
idle); and Vello never owns a render target — it renders into a
caller-provided wgpu `TextureView`, so the same texture is freely usable as
blit source/target and render target. The ownership/import question becomes real
at the Fuchsia port boundary, where images originate in sysmem
`BufferCollection`s and are imported as `VkImage`s (Carnelian already
demonstrates this dance with Forma); accordingly, the `render` trait keeps
target creation and ownership on the *application* side of the boundary so
a port can substitute imported images without inverting ownership.

### `PixelsMatch` and readback

`render` crate utility: texture → CPU buffer (handling wgpu's 256-byte row
padding), byte-exact compare, and on mismatch report first-diff coordinates
and dump both images plus a visual diff PNG to a scratch dir. Exposed three
ways: test assertions, a `SHAPELAND_CHECK_BLITS=1` runtime mode (step 4
above — slow, synchronous readback, debug only), and an `xtask`-style CLI
for eyeballing goldens.

### Headless tests and goldens *(answers OQ-14)*

- The `frameloop` state machine is tested **without any GPU**: a fake
  `BlitTarget` backed by CPU byte grids, where "render" stamps a
  frame-number pattern into damage rects. The blit-identity invariant and
  history model get exhaustive coverage here — fast, deterministic, runs on
  any CI.
- GPU integration tests run wgpu headless (no window): scripted N-frame runs
  asserting the invariant via real readback, plus golden-image tests of a
  static scene (small PNGs committed to the repo).
- CI policy: pure-logic tests always run. GPU tests probe for an adapter and
  **skip loudly** (visible in the log summary) when absent, and run on
  macOS runners when available; goldens are generated and verified locally
  either way. If drift between local GPUs and CI becomes a problem, revisit
  with a CPU renderer (vello_cpu) — folded into the OQ-8 research task.

## Portability notes

- `damage` and `frameloop` are core-portable (no graphics deps).
- All Vello/wgpu/winit types live in `render`/`harness`. A Fuchsia port
  swaps those two crates (real swapchain instead of the copy-to-surface
  shim) and keeps the rest.
- **Using Forma in a port** (the seam in practice — see "Decision: seam,
  not mode"): a Forma-backed port (1) replaces the blit-forward stage with
  a no-op and lets Forma's per-target tile cache heal each image;
  (2) keeps scene-side damage tracking — Forma reports nothing outward,
  and present-damage hints still need our rects; (3) guarantees preserved
  target contents and stable target identity (one `BufferLayerCache` per
  target); (4) swaps the blit-identity invariant for an end-to-end oracle
  (final pixels vs. a fresh full render); (5) accepts that blit/render
  attribution counters don't transfer — a self-healing backend's internal
  decisions are invisible, so measurement there is wall-clock only.

## Testing plan

Covered above: model-based `frameloop` tests (no GPU), headless GPU
invariant tests, goldens, plus the runtime blit-check mode. Perf counters
(pixels blitted / rendered / copied per frame) land here in skeleton form so
M5 has something to graduate.

## Alternatives considered

- **Render directly into surface textures + buffer age** — the honest
  swapchain approach; unavailable/opaque through wgpu on Metal. Revisit on
  platforms that expose it.
- **Single accumulation texture** — simpler, but sidesteps the exact
  mechanism the prototype exists to demonstrate (see honesty note).
- **Clip-layer damage emulation** — pushing a clip rect over an ordinary
  full-frame render still processes and rasterizes the whole scene;
  doesn't concentrate cost on damaged area.
- **Per-rect translated scratch rendering** — *never do this.* The trick:
  shift the scene by a damage rect's negative origin, render the full
  scene into a rect-sized temporary texture, paste the result back, repeat
  per rect. It re-processes the scene once per rect, and the pasted edges
  are seam factories the moment any non-local effect (blur) or
  antialiasing subtlety sits near a boundary — each temporary would need
  inflating by the effect radius to compensate. Flutter's Impeller shipped
  this shape and retreated from it (flutter#161626). Recorded as a lesson,
  not an option.

## Open questions introduced

- **OQ-18 — Native damage-render cost validation.** Does the vendored
  damage-rects render actually concentrate cost on damaged area (strip
  culling effectiveness), and how large is the per-frame fixed cost of
  whole-scene CPU-side processing? Instrument in M5; feeds the OQ-6
  threshold model.
