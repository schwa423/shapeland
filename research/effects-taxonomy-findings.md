# Effects taxonomy: findings

Status: synthesis (2026-12-22) of [the charter](effects-taxonomy.md) and
the notes in `effects-taxonomy-notes/`. No code, no design, no
measurement of our own. Feeds OQ-8, OQ-50 and `plan/background.md`
"Effects attached to scene-graph nodes".

**How to read the citations.** Notes are cited by file and section:
SP `skia-paint`, SL `skia-layers`, ID `impeller-design`, IS
`impeller-speed`, FF `flutter-framework`, AN `android`, CH `chrome`, FC
`fuchsia-ca-css`, VE `vello`, GP `gap-pass`, F1 to F8 the follow-ups, V
`verification` (V#n a claim, V C n a contradiction, V §3.n a correction;
V2#n a claim of its second pass, which has its own numbering).
Ours: SPEC `spinext/SPEC.md` (by rule), GSF
`spinext-gpu-scaling-followup.md`, VKF
`spinext-vulkan-feasibility-findings.md`, BG `plan/background.md`.

**Marks.** *(inference)* is this document's own conclusion. † marks a
fact that rests on follow-ups 5 to 8 and that no verification pass
re-checked: the second pass re-checked 14 claims of follow-ups 5 to 7,
all by reading and none by a run, and follow-up 8 not at all. Where a
V2 number is cited the claim was re-checked. Times are kept by
platform and backend: Metal and Vulkan, desktop and phone, are never
combined. GLES appears only where it explains a Vulkan or Metal number.

---

## 1. The answer

**The charter's question:** is "arbitrary nested effects" (layers plus
filter graphs) the right API shape for a compositor, or a small set of
node properties with special cases?

**Answer: something between, and much nearer the closed set.**

1. **On a node whose subtree other components contributed, offer a
   small closed set of effect kinds, not a graph.** One kind a node,
   chains written as nested nodes to a bounded depth, every effect
   allowed to be drawn as its unmodified input. Every compositor in the
   notes that sits on a trust line chose this or less (section 6). Two
   of the reasons do not depend on whether content is images or
   vectors: what a programmable effect over another party's pixels
   lets its owner do (F6 §1; V2#5), and knowing the set of pipelines before
   the first frame (SP "Graphite's answers"; AN §4).
2. **"Arbitrary nested effects" belongs one level down, inside a
   picture**, where one component draws its own content with its own
   renderer. That is where Skia, HWUI, Flutter and CSS put it (SL
   "Leads"; AN §1; FF §1; FC §3). Even there the set that real UIs use
   is small (F1 summary).
3. **Sort effects by what is computed, and give each sort its own
   mechanism** *(inference from sections 2 and 5)*:

| Sort | Members | Mechanism |
|---|---|---|
| Local, on a group | opacity, clips, (colour matrix, blend mode) | a property of the group; in Spinext it is evaluated per pixel with no intermediate image (SPEC R40, R48) |
| Shape known | shadow of a rounded rect or path, rounded clip | analytic or coverage-only; no subtree pixels; the common cases (F1) |
| Neighbourhood, on a subtree | blur, general drop shadow | the subtree becomes pixels; done around the renderer, output composited as an image |
| Backdrop-reading | backdrop blur, blend against what is behind | separate kind with its own damage, pass and trust rules; privileged |

### 1.1 Recommendation, with its strength

| Recommendation | Strength | Why that strength |
|---|---|---|
| Closed kinds on cross-component nodes; no graph, no client shader there | **Strong** | Five independent compositors, one attack literature, one precompile argument (sections 3.4, 5.3, 6) |
| Opacity and clip as plain group properties, not "effects" | **Strong** | Already exact in SPEC; every exemplar special-cases them (section 3.5) |
| Rounded-rect shadow and rounded clip as shape-based special cases | **Strong** on frequency, **moderate** on cost | Seen on every site and both toolkits (F1); cost evidence is desktop or source-reading only |
| Retain an effect's input and its output separately; keep opacity and whole-pixel placement out of the key | **Moderate** | Effects API code † and viz agree; no measured saving on a phone (section 4) |
| Backdrop blur as its own gated kind, clipped, counted, droppable | **Moderate** | Android, Wayland, Windows agree (F6 §1 †); none of it is about vector content |
| Vector knowledge lets less be materialized (raster at the blur's level, coverage-only shadows, damage-limited re-blur) | **Weak** | Inference only; no exemplar does it (F7 §7 †; GP §E) |
| Any ranking by cost on a Vulkan tile-based GPU | **Not supported** | No one has measured an extra pass in a frame on a phone (F2 §1; F8 §2c †) |

### 1.2 What would change it

- **The cost of a dependent pass on tilers.** If it is near the fixed
  cost of a frame (about 50 µs Mali, about 94 µs PowerVR, neither a
  bound; F8 §2 †), chains of small passes are dear, analytic special
  cases gain weight and nesting should be shallower. If it is a few µs,
  a richer closed set costs little.
- **Who the Vector API's clients are.** If every client of a session is
  in one trust domain, the trust argument falls away and only the
  pipeline and retention arguments remain; a closed-library graph
  (option C, section 6) becomes reasonable.
- **Usage in the UIs we target.** Masks and blend modes are common in
  web stylesheets and rare in shipped toolkits and observed pipelines
  (F1 summary). A web-engine client would move them up.
- **The Effects API changing shape in review** (FC §1.5; F7 †).

### 1.3 Decisions for the owner

| # | Decision | Options | Pick |
|---|---|---|---|
| 1 | Shape of effects on nodes | (a) fixed properties only; (b) closed kinds, one a node, nested to a depth; (c) closed-library graph; (d) open graph and shaders | **(b)**, as the Effects API. (d) only inside pictures, later |
| 2 | What crosses the renderer boundary | (a) groups with opacity and clip only, everything else around the renderer; (b) also colour matrix and blend modes where a renderer offers them | **(a)**. Spinext has them (SPEC R13); the rest is rare (F1) and can always be done around |
| 3 | Shadows | (a) a shape-based shadow (caster path, offset, sigma, colour) as a node or picture primitive; (b) only a drop-shadow effect over a subtree; (c) both | **(a) first**, (b) as a later kind. The 2.5D plan's projected, sharp-edged shadow is a third thing with its own mechanism (section 5.5) |
| 4 | Backdrop blur | (a) leave out; (b) a region-shaped kind behind a stronger gate, clipped to its node, with a hard count and a stated fallback; (c) general backdrop filters | **(b), specified now, built late** |
| 5 | Retention contract | (a) none (Impeller); (b) output and input kept, keyed on input revision and parameters separately, never stale; (c) as (b) and stale allowed on request (SurfaceFlinger) | **(b)**; (c) only with a measurement that asks for it |

### 1.4 The gap pass's hypotheses, tested

| | Hypothesis | Outcome |
|---|---|---|
| H1 | Phone compositors converge on a closed property set with analytic fast paths and one escape hatch, and retain inputs, not outputs | **First half supported, with a scope: it holds across a trust line, not inside an app's own renderer. Second half refuted as worded:** viz retains inputs (CH §7), but HWUI, the Effects API †, SurfaceFlinger's throttled blur, Core Animation and Chrome's UI shadows retain outputs (AN "Retention"; F7 §1; FC §2; F4 §2). The escape hatch exists only behind a pixel-reading permission (V2#5) |
| H2 | The useful line is local against neighbourhood | **Supported as the first cut; two more axes are needed.** Known shape turns a neighbourhood effect analytic (SP §3; AN §3); reading the backdrop changes damage, passes and trust whatever the reach (CH §8; F6 §1 †). Local is not free either: group opacity needs isolation unless children do not overlap (FF §5; CH §2), and blending defeats hidden-surface removal on both phones measured (F8 §4 †) |
| H3 | Dropping cross-frame retention buys a better tail and costs the average where content is static under an animated property | **Cost side: consistent, cause still inferred** (V table 1b; V §4). **Tail side: not shown.** The tail gain is credited to shader compilation (ID §2; IS §1); the one figure tying retention to a worse tail is from Skia with its cache switched off (V#11). No author of a removed cache said it cost more than it saved (F3 summary) |
| H4 | On tilers the exemplars disagree about MSAA, so the cost of a pass cannot be taken from any of them | **Confirmed, and wider than MSAA.** They also disagree on destination reads by vendor (V C13, C18; V §3.7, §3.8), and no source has the time of an extra pass (F2 §1; F8 §2c †) |

---

## 2. Part 1: the taxonomy

By what is computed. "Level": G geometry, P paint, L layer or group, B
backdrop. "Reach": local (each output pixel from the pixel beneath) or
neighbourhood. The last column is *derived* here unless a note is cited
(GP §A1 found that no note states it for layer effects): T transform, C
clip, O opacity; "yes" means the effect may be applied before or after
with the same result.

### 2.1 Sources, geometry, coverage

| Effect | Computes | Inputs | Level | Offscreen | Bounds grow | Reach | Commutes with T / C / O |
|---|---|---|---|---|---|---|---|
| Solid, gradient, image paint | colour = f(local xy) | stops, image, matrix | P | no | no | local | yes / yes / yes (SP §1) |
| Picture or pattern paint | a picture rasterized to a tile, then tiled | picture, tile, scale | P | yes, the tile (SP §1) | no | local | scale changes the tile / yes / yes |
| Noise, runtime shader | colour = program(xy) | uniforms, children | P | no (SP §6) | no | local | yes / yes / yes |
| Stroke | outline of a path at a width | width, cap, join, miter | G | no | by the inflation radius (SP §5) | n/a | only if applied before T / yes / self-overlap needs care (SP §5) |
| Dash, trim, corner rounding | new geometry, on the CPU | intervals, phase, radius | G | no | none; 1D and 2D path stamps unbounded (SP §4) | n/a | applied in local space (SP §4) / yes / yes |
| Anti-aliasing | fractional coverage at edges | geometry, sample rule | G | no (analytic, MSAA or SDF; F4 §3; ID §1) | under 1 px | local | not with scale or rotation of kept coverage (F4 §1) |
| Clip: rect, rounded rect, path | coverage of content × coverage of clip | clip shape | L or G | no: scissor, analytic, depth or stencil; else a mask (SL §3) | shrink | local | same space only / yes / yes |
| Soft clip, alpha or luminance mask | content × mask value | mask image, shader or content | L | yes when the mask is content (FC §2.3, §3.4) | shrink | local | yes / yes / yes |
| Mask blur | blur of the geometry's coverage, then paint | sigma, style | G | none for rect, rounded rect, circle; else an alpha surface (SP §3) | about 3 sigma (SP §3) | neighbourhood | similarity only (SP §3) / **no** / yes |

### 2.2 Compositing, filters, colour

| Effect | Computes | Inputs | Level | Offscreen | Bounds grow | Reach | Commutes with T / C / O |
|---|---|---|---|---|---|---|---|
| Blend, coefficient modes | fixed-function blend | mode | P or L | no (SP §7) | no | local | yes / yes / yes |
| Blend, advanced and non-separable | function of source and destination pixel | mode | P or L | a destination read: fetch, input attachment or copy (SP §7; F2 §3a) | no | local, reads beneath | yes / yes / **no** |
| Group opacity | composite the group, then scale once | alpha | L | a group buffer, unless children cannot overlap or there is one child (FF §5; CH §2) | no | local | yes / yes / n/a |
| Isolation, layer | a separate compositing stack | bounds | L | yes | no | local | yes / yes / yes |
| Colour matrix, table, colour space | per-pixel colour map | matrix, table | P or L | no on a paint; on a layer folded into the restore (SP §2; SL §1) | no, unless it changes transparent black (SL §2) | local | yes / yes / only if linear and alpha-preserving (SP §2) |
| Dither | ordered noise before quantizing | bit depth | P | no (SP §8) | no | local | not with T (device pattern) |
| Blur of a layer | Gaussian of the layer's pixels | sigma an axis, edge mode | L | 1 layer + N halvings + 1 or 2 kernel passes (F2 §3b) | 3 sigma (CH §1), 3.25 in the Effects API (F7 §4 †) | neighbourhood | translation, uniform scale with sigma scaled; rotation only if isotropic / **no** / yes |
| Drop shadow of a layer | colour × blur(offset(alpha)), merged under the source (SL §2) | offset, sigma, colour | L | as blur | output one way, source the other (VE §2) | neighbourhood | as blur / **no** / **no** (a faded group and its faded shadow differ from fading both as one) |
| Morphology, convolution, displacement, lighting | kernel or map over neighbours | radius, kernel, map, light | L | 1 or more (SL §2) | radius; lighting fills the clip (SL §2) | neighbourhood | no in general |

### 2.3 Backdrop, shadows from geometry, text, sampling

| Effect | Computes | Inputs | Level | Offscreen | Bounds grow | Reach | Commutes with T / C / O |
|---|---|---|---|---|---|---|---|
| Backdrop blur | filter of what is already drawn beneath, clipped to a shape | sigma, region, edge mode | B | the parent is split, plus the blur's passes (F2 §3b; ID "Backdrop filters") | output: none; input: region grown by the kernel (SL §2) | neighbourhood | no / no / **no** (CH §7: opacity over backdrop and content as one group) |
| Backdrop colour filter or blend | per-pixel function of what is beneath | matrix, mode | B | a destination read or a split | no | local | yes / yes / no |
| Elevation shadow | ambient and spot shadow from a caster outline, a height and a light | path, z, light position and radius | G | none: analytic for rounded rects (Ganesh only, V §3.6), else a mesh, else a blurred fill (SL §4) | by height and light (2× the shadow length in SurfaceFlinger, AN §3) | neighbourhood by definition, analytic in practice | translation free, 2×2 fixed (SL §4) / no / with care (AN §2: transparent occluder flag) |
| Text | per-glyph coverage from an atlas, or paths; blur spent per glyph on the CPU | run, font, matrix | G | no, except large colour glyphs (F4 §1) | stroke, blur | local | integer translation, clip, opacity; **not** scale or rotation (F4 §1) |
| Image sampling | weighted texels: nearest, linear, cubic, mips | filter, level | P | no; mip chains cost passes when made (F4 §4) | no | small neighbourhood in source space | scale picks the level |

**Reading of the tables** *(inference)*. Three properties decide
everything in section 5: whether the effect needs pixels of the
*subtree* (reach), whether it needs pixels of *someone else* (level B),
and whether it commutes with clip and opacity (only local effects do,
which is why they can be node properties in any order and the others
need a stated order, as CSS gives: filter, clip, mask, opacity; FC §3.1).

---

## 3. Parts 2 and 3: who provides what, and how

### 3.1 The three renderers

| Class | Skia (Ganesh, Graphite) | Impeller | Vello (classic compute; sparse CPU and GPU) |
|---|---|---|---|
| Paints | The whole paint tree becomes one fragment shader; gradients by stop-count class; picture shader through an offscreen tile; client SkSL (SP §0, §1, §6) | A fixed shader per source, compiled at engine build; gradients in three device variants; client shaders compiled at app build (ID "Gradients", "Runtime effects") | Gradients and images; no client shader (VE §1) |
| Geometry | Path effects on the CPU; strokes tessellated on the GPU in Graphite (SP §4, §5) | Paths flattened on the CPU each draw; stencil-then-cover; no path effects, a decision of scope (ID "paths"; V#19) | Strokes on the GPU (classic) or CPU (sparse); dashing on the CPU (VE §1) |
| Anti-aliasing | Analytic for rects, rounded rects, text, blurs; paths by MSAA tessellation, or a CPU atlas at sample count 1 (F4 §3; F2 §3a) | 4× MSAA for everything; SDF shapes added on desktop only (V#20; V C9) | Analytic area coverage (VE §2) |
| Clips | Ganesh: scissor, up to 4 analytic shapes, then one mask or stencil. Graphite: geometry, scissor, one analytic shape, then depth-only draws, or a CPU atlas without MSAA (SL §3) | Depth buffer; scissor for aligned rects; edges from MSAA only (ID "Clips") | Clip layers in the fine stage's blend stack; non-isolated clips in sparse (VE §1, §2) |
| Mask blur | Analytic for rect, rounded rect, circle; else an alpha layer and a blur (SP §3) | Analytic for rect, uniform rounded rect, circle, superellipse; a weighted mesh for other solid shapes; else mask, blur, composite (ID "Filters"; V C8) | Analytic blurred rounded rect as a paint, one radius (VE §1) |
| Layers, group opacity | Offscreen; alpha and colour filter folded into the restore; a layer around one draw elided (SL §1) | Offscreen from a target cache; opacity pushed into children that can absorb it (ID "Layers") | Classic: a per-pixel blend stack, no texture. Sparse CPU: inlined. Sparse GPU: a texture for **every** layer (VE §2) |
| Advanced blends | Destination read. Metal: framebuffer fetch. Vulkan: input attachment in Graphite on every vendor; Ganesh copies on Adreno (SP §7; F2 §3a; V §3.8) | In-pass read where trusted; else the pass ends and is copied back (ID "Blend modes") | In the blend stack; some modes panic on the GPU renderer when not isolated (VE §1) |
| Image filters | A DAG, evaluated lazily; transforms, crops and colour filters deferred without a pass (SL §2). Blur: halve until sigma ≤ 4, then 1 or 2 kernel passes; mirror edges supported (F2 §3b; V §3.15) | A tree; each node renders its input to a texture first. Blur: downsample, Y, X; single-sample (ID "Filters"; V C7) | Classic: none, and none planned. Sparse: blur, drop shadow, offset, flood, linear chains only (VE §1, §3) |
| Colour filters | Folded into the paint or deferred in the filter result (SP §2; SL §2) | Folded on the CPU, else into the image shader, else an offscreen pass (ID "Filters") | Absent; a colour matrix is in an open change (VE §1) |
| Backdrop | Snapshot of the parent, filtered into a new layer; the parent's pass is split (SL §2; F2 §3b) | Pass ends, backdrop redrawn into a new pass, clips replayed; one capture shared by id within a frame (ID "Backdrop filters") | None, in any of the three (VE §1) |
| Elevation shadow | Analytic op in Ganesh; Graphite gets the mesh, with no tessellation cache (SL §4; V C14) | One blurred, offset path; no ambient part, a chosen approximation (V#18) | The blurred rounded rect only (VE "Looked for") |
| Text | Atlas of glyph coverage in several sub-run kinds; a blur is applied per glyph on the CPU and cached as a glyph (F4 §1) | Skia rasterizes glyphs, Impeller keeps the atlas; a cache for blurred text (ID "Text"; V#15) | Outlines as paths; a glyph atlas is experimental and off (VE "Retention") |

**Graphite, as Skia's own answer** (SL §6; SP "Graphite's answers";
F2 §3a): a depth value per draw so opaque draws reorder and clips do not
enter shaders; a small set of pipelines that a client can precompile,
provided it declares its effects as *structure* with values left out
(V#23); a missing pipeline blocks the frame. On Vulkan it has no
compute and no storage buffers, always reads the destination through an
input attachment, and one render pass is one draw pass, so passes that
read 1:1 are never merged. Android's compositor runs it at sample count
1, so a general path there is rasterized on the CPU (F2 §3a; V §2,
"Follow-ups against earlier files"). Whether it is live on shipped phones is not established (F6 §3
†). Its published gain, about 15% on MotionMark, is from a MacBook Pro and
says nothing about phones (SL §6; F6 §3 †).

### 3.2 Impeller: what it traded, what it gained

**In one line:** it bought a bounded, ahead-of-time shader set and a
better worst frame, and paid with every form of cross-frame retention of
drawn content, with analytic path anti-aliasing, and, on low-end phones,
with the average on scenes that Skia's raster cache used to serve.

| Traded away | Gained | Source |
|---|---|---|
| Shaders generated at run time from the paint graph | Fewer than 50 hand-written shaders compiled at engine build; no compile during a frame | ID §2; IS §1 |
| The raster cache (never enabled: declined in 2022-03, reasons written 2023 from a Skia experiment) | No cache heuristics; predictable memory | F3 §5; V#11, V#12; V §3.3 |
| Cached tessellations and path masks (two attempts unmerged; the first closed by its author over a reverted dependency and weak invalidation) | An uncached path made fast instead: stencil-then-cover | V#14; V §3.5; ID "paths" |
| Analytic coverage for paths | One anti-aliasing method independent of geometry (4× MSAA), with clips in the depth buffer | ID §2; V#20 |
| Software and web backends; partial repaint on Vulkan | About 100 KB of binary against Skia's GPU code | ID §2; V#40; IS §4 |

**Average against tail** (raster-thread time, not GPU time; V §3.2):

| Platform, device, period | Average | Tail | Source |
|---|---|---|---|
| **Vulkan**, Pixel 7 Pro, gallery, 2023-10 to 2024-07 | parity to 22% better | p90 from 4% better to 19% worse; p99 36 to 56% lower; worst frame 22% better in 2023-10, 43 to 67% later | V#1, table 1a |
| **Vulkan** (inferred), low-end lab phone, at the 2024-07 switch | animated opacity 3.85× worse, colour filter and fade 2.7×, backdrop grid 2.1×; gradients 1.8 to 1.9× better, cubic paths 1.5× better | not tabulated for these scenes | V#3, table 1b |
| **Metal**, iPhone 11, gallery | ahead to early 2024; 1.3 to 1.7× behind 2024-02 to 2024-10, not explained by GPU work | worst frame 3.6 to 11.6× better in every window | V#5, table 1c |
| **Metal**, macOS, 2026 | behind in 2026-04, level in 2026-12 | p99 8.91 against 2.70 ms | V#5 |
| First frame, **Vulkan**, low-end phone | 405 to 1,025 ms at the switch; 540 in 2026-12 | | V#8, table 1d |

- **Is the gain jank removal or throughput?** Jank removal, on the
  evidence: the consistent win is p99 and worst frame; the average
  moves both ways (IS "Short answer"; V#1, V#5). No Skia baseline
  exists on phones after 2024, so later throughput work cannot be
  compared (V#2).
- **The raster-thread metric leaves out the larger half.** On the Pixel
  7 Pro in 2026-12 (Vulkan) Impeller's average GPU time exceeds its
  average raster-thread time in every scene tabulated (animated blur
  backdrop 5.24 against 1.90 ms), and Skia has no GPU-time counterpart
  there (F5 §2.3 †). Dashboard Vulkan GPU times from 2025-01-06 to
  2026-11-19 are wrong, small rather than zero, and unusable (V2#1).
- **Same-phone GPU load or energy against Skia:** one reporter, two
  phones, and two things change at once (Impeller on Vulkan against
  Skia on GLES), so neither is a renderer comparison on one API:
  whole-phone current 3.8 to 7.7% higher (Xiaomi 14); GPU clocks a
  second 2.8× at the peak of a near-idle scene (Redmi Note 14 Pro+)
  (V2#2). Not reproduced by the team.
- **That the missing cache caused the 2 to 4× regressions** fits the
  scenes that regressed and is stated by no source (V §4).
- **Pipeline variants** are still built on demand. One report has two
  builds of about 17 and 35 ms dropping frames on a Pixel 8 Pro; until
  2026-10 no draw of the golden suite (a Metal-labelled run) used a
  prebuilt variant (V2#3). Removing 10 of 27 on-demand builds changed
  neither p99 nor worst frame on the dashboards, and profiled stalls on
  two Adreno phones were the driver's memory allocation (F5 §3.4,
  §3.5 †).

**Missing Skia effects: design or priority?**

| Gap | Verdict | Source |
|---|---|---|
| Shaders fused at run time from arbitrary stages | **Design**: the one fundamental gap; longer chains pay in passes | V#16; ID §3 |
| Analytic anti-aliasing of arbitrary paths | Follows from the chosen pipeline *(inference in the notes)* | V#20 |
| Ambient part of the elevation shadow; light radius of 1 where Skia's side has 1.33 | Chosen approximation; an integer division | V#18 |
| Cubic sampling; blurred text with a non-solid paint | Unprioritized, open since 2022 and 2023 | V#19; ID §3 |
| Path effects | Scope: the framework never exposed them | V#19 |
| Drop shadow, displacement, lighting, table filters, noise, picture shaders | **Not Impeller's**: the display list lacks them on both engines (8 image filters, 4 colour filters, 1 mask filter) | V#17 |

### 3.3 Consumers: what they expose and what they special-case

| Consumer | Exposes | Restricts, special-cases | Source |
|---|---|---|---|
| Flutter framework | Ten layer operations: transform, clips, opacity, colour filter, image filter, backdrop filter, shader mask, picture | Clips and transforms stay in the picture unless a descendant composites; opacity and image filter change without re-recording children; sibling backdrops share one capture; elevation is drawn into the picture | FF §1 to §3 |
| Flutter, over a platform view | A fixed mutator list: clips, transform, opacity, backdrop filter | Anything else is not represented; on Fuchsia, shaped clips become boxes and a backdrop filter is ignored, without a report; Flutter's own content reaches Flatland as frame-sized images (V2#10) | FF §5; F6 §4 |
| Android toolkit | Fixed node properties (alpha, transform, outline clip, elevation) and a filter DAG that applies only at a node boundary | Alpha without a layer when rendering does not overlap (the default); rounded-rect outline is clip and shadow caster at once | AN §1, §2 |
| SurfaceFlinger | Per layer: alpha, colour matrix, corner radii, background blur and regions, shadow; in 17 QPR2 also border, box shadows and one shader | Each has a stated bounds rule; all force GPU composition; the composer HAL can express none of them | AN §3; V#31, V#32 |
| Chrome | The CSS set through an effect tree; per quad only transform, rect clip, one rounded-rect or gradient mask, opacity, blend | Everything else is a render pass. Rounded corners analytic unless elliptical, nested or under a non-translation; group opacity over one layer folded; a one-quad pass drawn directly | CH §2, §3, §7 |
| Chrome to the system | Buffers only on Android: no opacity, corner, blur or shadow is handed to SurfaceFlinger | Rounding of an underlay is a hole punch drawn by Skia | V#34; CH §7 |
| Flatland, Flatland2 | Translation, scale, quarter turns; per-child opacity that is explicitly not group opacity; rect clips; two blends | No rounded clip, mask, blur, shadow, backdrop. Chosen so a frame can be scanned out; direct scanout is all or nothing over all displays | V#35 to V#37; V §3.12 |
| Core Animation | A fixed property list; filters and backdrop filters not on iOS | Shadow from an explicit path avoids an offscreen pass; corner radius with bounds masking avoids one; a rasterize flag keeps a bitmap | FC §2; V#30 |
| CSS, SVG | A declarative graph; ten shorthand functions; fixed order filter, clip, mask, opacity | Every effect defined as an offscreen group; fast paths left to implementations; Chrome's current code drops filters on cross-origin frames (planned for M150; V2#4) | FC §3 |
| Wayland; Windows | A blur *region* with no radius; a backdrop brush whose pixels the app cannot read; effect graphs from a closed library | The compositor owns the algorithm and may withdraw it | F6 §1, §6 † |

**The hole punch** recurs in three systems as the way to keep video or
protected content on a display plane under UI: Flatland2's alpha 0 with
REPLACE (FC §1.2), SurfaceFlinger's peek-through layer in a cached set
(AN §3), viz's underlay, where the hole carries the anti-aliased rounded
edge (CH §7). It is a property of how a layer blends, not an effect over
content.

### 3.4 The Fuchsia Effects API (in review; nearest precedent)

All from FC §1.5 and F7. The patches are under review, not in the
public tree, and may change. The second verification pass read them for
retention, targets, pass counts and nesting (V2#11 to V2#14); the other
rows are †.

| Aspect | As implemented |
|---|---|
| Gate | A mix-in protocol on the session, enabled by a trusted-factory flag; otherwise its calls close the channel |
| Shape | Four methods. One effect a transform, kind fixed at creation, parameters sticky. Applies to all descendants, other sessions' content included. Hit testing unchanged |
| Kinds | Blur (the radius *is* sigma; Gaussian or dual Kawase by hint) and swirl. No shadow, no backdrop blur, no mask, no chain on one transform |
| Nesting | To depth 8 across sessions; deeper is ignored with a log line and drawn unfiltered (V2#14). The plan had left nesting out (F7 §6) |
| Opacity | Inherited opacity is divided out of the input and applied once to the output: group opacity |
| Clips | At or above the transform bound input and output; the blur's input runs past the clip by the kernel's reach |
| Fallback | An effect may always render as its unmodified input; captures may omit it |
| Bounds | Input box grown by ceil(3.25 sigma), cut at the display and the clip |
| Targets | Display-sized whatever the effect's size (10.4 MB at 1080×2400), so the output can be scanned out as a display layer; one a live effect, nested or not, so a chain of 8 holds 8; no hard cap (V2#14; F7 §2) |
| Passes | Gaussian 3 to 13 a miss, 2 to 7 when only parameters changed (both axes, sigma under 192 px, flatten at half size; V2#13); a blur smaller than the screen that is growing usually misses. Each pass a Vulkan render pass that stores; nothing merged; no compute; no vendor-specific code (F7 §5) |
| Cost | **None measured.** Plan figures (0.8 to 0.9 ms for a full-screen downsampled Gaussian at 1080×2400) are a **model** resting on an assumed 0.03 ms a pass, use Android's radius (sigma = 0.577 radius), and do not describe the code as written (F7 §8a †) |

Its retention is in section 4.2; what it assumes about image layers is
in section 5.2.

### 3.5 The four common effects, side by side

| | Drop or elevation shadow | Backdrop blur | Group opacity | Rounded clip |
|---|---|---|---|---|
| Skia | Rect or rounded rect with a mask blur: one analytic draw (F4 §2). Elevation: analytic in Ganesh only (V §3.6). Inset shadows: no fast path, no cache (F4 §2) | Parent split; N + 2 + 2 passes, 6 at sigma 10 (F2 §3b, counted from code) | Layer; alpha folded into the restore; a one-draw layer elided (SL §1) | One analytic shape a draw, else mask, stencil or depth (SL §3) |
| Impeller | Analytic for uniform rounded rects; unequal corners fall to a mesh or a Gaussian (V C8) | Pass break, full-target redraw, three blur passes; captures shared within a frame (ID §1b) | Pushed into children when they can absorb it (ID "Layers") | Depth write; no analytic edge (ID "Clips") |
| Vello | Analytic blurred rounded rect, all three renderers; drop-shadow filter in sparse (VE §1) | None | Free in classic's blend stack; a texture in sparse GPU (VE §2) | Clip layers; rect fast path (VE §1) |
| Flutter | Drawn into the picture, not a layer (FF §2) | Always a layer; damage widened by a readback region (FF §5) | Deferred down the tree; a layer only where children overlap; text always counts as overlapping (FF §5) | In the picture unless something below composites (FF §2) |
| Android apps | Analytic op before the caster; one light a window (AN §2) | A `saveLayer` with a backdrop; never cached; redrawn in every frame its window draws (AN §1; V2#8) | Per-draw alpha by default; a layer only when rendering overlaps (AN §1) | Outline clip, analytic (AN §1) |
| SurfaceFlinger | Fixed property; box shadows in one pass from a 256×1 table (AN §3) | Layers beneath go offscreen once; about seven small passes whatever the radius; regions of one radius share a blur; only the front-most 10 unprivileged requests honoured (AN §3; V2#5) | Alpha multiplies down; plane alpha where the composer takes the layer (AN §3) | Geometry in the draw; forces GPU composition unless punched through a cached set or drawn by the app (AN §3) |
| Chrome | Painted into tiles; Chrome's own UI uses a cached nine-patch and cross-fades two instead of animating a blur (F4 §2) | A render pass; never an overlay; its whole rect is damaged when damage beneath meets it (CH §5, §8; V#41) | A surface only if the effect controls two or more layers (CH §2) | Shader rounded rect on the quad; a mask surface otherwise (CH §3) |
| Core Animation | Cached once when given a path (V#30) | Copy out, filter, copy back; five passes on iOS 8 hardware (FC §2.3; V2#9) | A flag; "may reduce performance" (FC §2.1) | Corner radius with bounds masking; other masks cost a pass (FC §2.3) |
| Effects API † | none | none | Applied once to the effect's output | Rect clips only |

### 3.6 How often real UIs use each

No source measures effects a frame, area covered, or native apps (F1
"Looked for"). The proxies count different things and must not be added.

| Class | Evidence | Reading |
|---|---|---|
| Rounded rect, rounded clip | Analytic clip pipelines on all 9 top sites; 50 of 249 Android compositor pipeline labels; default in both toolkits (F1 §1, §3, §4, §6) | Common everywhere |
| Rect-shaped blurred shadow | The only effect beyond fills, text and clips on all 9 sites; two shadow forms among the most-hit compositor labels; default elevation in few Material 3 components (F1 §1, §3, §4) | Common; Material 3 uses fewer at rest than its tokens suggest |
| Opacity | 76 of 249 compositor labels; the most animated property with transform (F1 §2b, §3, §6) | Common, mostly in transitions |
| Backdrop blur | Declared on about 40.5% of Chrome page loads (the open source; V §3.16); default in Cupertino bars, absent from Material in Flutter and Compose; system UI on Android, and growing (F1 §2a, §4 to §6) | Platform chrome, not app content |
| Foreground blur | Colour-target blur passes on up to 4 of 9 sites, not separable from backdrop (F1 §1) | Some |
| Colour matrix | 57 of 249 compositor labels (dimming, colour); up to 2 of 9 sites (F1 §1, §3) | A compositor matter |
| Masks | DstIn on up to 5 of 9 sites; none in toolkits (F1 §1) | Web only |
| Blend modes other than source-over | Multiply on 1 of 9 sites; isolated uses in toolkits (F1 §1, §6) | Rare |
| Shaped clips | clip-path declared on about 48.7% of page loads (V §3.16), but nearly nine in ten uses in 2022 were a rect inset that draws nothing (F1 §2b) | Overstated by declarations |
| Morphology, displacement, lighting, convolution, noise, filter graphs | No pipeline on any of the 9 sites; none in toolkits (F1 summary) | Not used |

Blur radius is animated in Android's shade and in a few toolkit
transitions (F1 "Retention"): real, and confined to transitions.

---

## 4. Retention

**Conclusions.**

1. Exemplars keep one of three things: nothing (Impeller, Vello, Skia
   across frames), the **input** of an effect (viz render passes, HWUI
   layers, the Effects API's second level), or its **output** (HWUI's
   filtered layer, Flutter's raster cache on Skia, the Effects API's
   first level, Chrome's and Core Animation's shadow bitmaps).
2. What makes a parameter free to animate is **whether it is in the
   key**, not which renderer. Opacity and whole-pixel translation are
   free wherever something is kept; blur radius is free only where the
   input is kept or the shape is analytic.
3. Removed caches were removed for being unused, wrong or in the way,
   never because a hit cost more than a redraw (F3 summary).
4. Spinext already retains what the analytic and local classes need
   (coverage, by raster, independent of placement). It retains nothing
   a neighbourhood effect needs *(inference, section 4.4)*.

### 4.1 Per effect: what is kept, by whom

| Effect | Kept | Key | Invalidated by | Animates free | Source |
|---|---|---|---|---|---|
| Rect or rounded-rect shadow, analytic | Nothing; Graphite's shader reads one parameter-free table | none | n/a | sigma, radii, size, colour, position | SP §3, "What animates free" |
| The same as a nine-patch (Chrome's own UI) | A small bitmap | corner radii and shadow values | a new elevation | position, size; elevation by cross-fading two | F4 §2 |
| Shadow from an explicit path (Core Animation) | The shadow bitmap | the path | path, radius | position, opacity | V#30 |
| Elevation shadow of a general path (Ganesh) | The tessellated mesh | 2×2 matrix and parameters; translation left out | scale, rotation, height | translation | SL §4 |
| Mask blur of a general path | Nothing: re-blurred every draw | | | nothing | SP §3 |
| Blurred text | Skia: the blurred glyph, with sigma in its key. Impeller: a bounded cache (240 frames, 8 MB) | glyph, size, sigma | scale, sigma | integer translation, colour, opacity | F4 §1; ID "Retention" |
| Group opacity | Skia-Flutter: the children, only when they cannot absorb opacity, after 3 frames. HWUI: a hardware layer, damaged rect re-rendered. viz: the pass's contents. Impeller, Vello: nothing | picture identity and matrix without translation (Flutter); node (HWUI); pass id (viz) | any change of content | alpha | V §3.11; FF "Retention"; AN §2; CH §7 |
| Rounded clip | Nothing; analytic. Chrome's mask textures were replaced by the shader in 2019, with memory and latency gains | | | radii, position | CH §3 |
| Layer blur | Skia: nothing across frames, on any backend, ever (V §3.1). HWUI: the filtered output, filters compared by pointer (V §3.9). Flutter on Skia: the filtered output. Effects API: both levels (4.2) | | content; a new filter object (HWUI) | alpha; position where the key omits it | SL "Retention"; AN "Retention"; FF "Retention" |
| Backdrop blur | SurfaceFlinger: the blurred backdrop, reused stale or a frame late under a throttle, and baked into a cached set when what is beneath is static; regions of one radius share one blur. HWUI: nothing, redrawn every drawn frame (V2#8). Flutter: one capture shared within a frame only | | anything beneath | (SurfaceFlinger) the panel's own content and alpha | AN §3, "Fast path" table; FF §1 |
| Layers of a compositor | SurfaceFlinger's cached sets: per-device, off by default; compared by a hand-kept field list that misses shadow colour and rounded-to-rounded corner changes (V2#7) | hash and listed fields | buffer update, listed fields | | AN §3 |
| Pipelines | Ganesh: a persistent program cache. Graphite: precompiled from declared structure. Impeller: built ahead. Android's compositor: 105 settings precompiled in 17 QPR2 | effect structure, not values | a new structure | every value | SP "Retention"; V §3.13 |

**A lesson that recurs** *(inference from V2#7, V §3.9, F3 "Retention")*:
a cache compared by a hand-kept list or by pointer is wrong in one
direction or the other. Derive the key from what the cached draw
actually reads.

### 4.2 The Effects API's two levels

From F7 §1; keys and limits re-checked by reading (V2#11, V2#12).

| | Level one: finished output | Level two: flattened input and blur pyramid |
|---|---|---|
| Key | transform handle and occurrence, a display | the same, a display |
| Compared | each contributing session's snapshot (by pointer), released images, resolved layer stacks with scene position and inherited opacity taken out, nested effects' output revisions, parameters | the same without parameters |
| Limits | none: one display-sized image a live effect; dropped in the first frame without the effect | 4 entries, 1 protected, dropped after 120 idle frames; a count, not bytes |
| On a hit | scanned out or composited again | 2 to 7 passes in place of 3 to 13 |

| Change | Redone |
|---|---|
| Opacity above the effect, set by another session | nothing |
| Radius, by a session that owns no layer in the run | the blur from the kept pyramid |
| Radius or opacity, by a session that also owns layers in the run | everything (a test fixes this for radius) |
| Position, scale or clip of the effect | everything: outputs are in screen space |
| One layer inside | everything; no partial re-render |

So it serves a window manager blurring others' content and does not
serve a program animating a blur over its own (F7 §1c; V2#12). Both
limits come from what a compositor of images can see: a snapshot
pointer and screen-space rectangles (F7 §7, inference there).

### 4.3 Caches others removed

| Cache | Fate | Stated reason | Source |
|---|---|---|---|
| Vello: recorded strips, replayed | Added 2025-08, removed 2026-05 | Unused and in the way of other work. One rough figure: 13.76 ms fresh against 0.10 ms replayed, single runs, desktop | F3 §1 |
| Skia Ganesh: hoisted layers kept across frames | Removed | Ghosting on tiled clients; later no stated reason | F3 §2 |
| Skia: GPU image-filter results across frames | Never existed (V §3.1) | | F3 §3 |
| HWUI: path, tessellation and other caches | Went with the renderer that owned them | Replacement by Skia | F3 §4 |
| HWUI: cached filtered output | Restricted | A GL fence bug | F3 summary |
| Flutter raster cache, under Impeller | Declined at birth, 2022-03, with no reason in the change; reasons written in 2023 rest on Skia with its cache switched off (2.5 ms p90, 325 ms worst frame) and on an iPhone 13 Pro on Metal with wide gamut, where storing won only with texture reuse | Predictability, memory | F3 §5; V#11, V#12; V §3.3, §3.4 |
| Impeller: tessellation cache (6.35 to 0.67 ms in its benchmark) | Unmerged; closed by its author | A reverted dependency and weak invalidation | V#14; V §3.5 |

Translation-only replay of recorded content landed nowhere (F3
"Retention"). Lessons the notes draw: matrices leak as keys through
float error; identity must survive re-recording; a cache at the level
of drawing commands spreads through the API; the gain from reordering
is separate from the gain from reuse (F3 "Retention").

### 4.4 Spinext today, and what each class would add

Today (SPEC R11, R12, R13, R44; GSF §6, §10): a raster lives in its own
pixel grid and placing it never changes it; an instance places it at a
whole-pixel offset with a colour, an opacity and a clip rect; a group
has an opacity and optionally a clip raster; a render writes exactly
the damaged tiles. Per-tile coverage kept by placement would serve a
whole-pixel pan with blending only (GSF §6, by reasoning, not built),
at a byte a pixel of every slot (47 and 163 MB on the hardest scene),
less with a shared marker for solid tiles and unallocated empty slots
(GSF §10).

| Class | Already retained | Free today | Would add *(inference)* |
|---|---|---|---|
| Group opacity | Coverage of every raster | Opacity: blend only, over the group's damage | Nothing |
| Clip, any path | The clip's raster | Clip opacity, whole-pixel clip offset | Nothing; a changed radius is one new raster |
| Shape shadow | The caster's raster, if it is drawn | | A one-channel blurred coverage image, keyed on caster raster and sigma; free: offset, colour, opacity. For rounded rects nothing at all, if evaluated analytically where images are composited |
| Subtree blur | Coverage of the subtree's rasters | | Level two: the subtree as pixels at the blur's working scale, in the effect's own space, re-rendered only over damage. Level one: the output; free: opacity, whole-texel offset |
| Backdrop blur | | | The frame beneath the panel over the panel's region grown by the kernel's reach; valid only while nothing there is damaged |

---

## 5. Part 4: what each class means for a retained vector scene graph

**Conclusions.**

1. **The renderer boundary can stay as it is.** Every effect in the
   closed set reduces to "render this part of the scene into this
   target at this scale, over this damage", which the boundary already
   has, plus passes over images outside it *(inference)*. Group opacity
   and clip are the only effects inside the renderer, and they are
   scene structure (SPEC R13), not effect logic.
2. **Vector knowledge helps the common effects most and the general
   blur least** *(inference)*. Shadows of known shapes and rounded
   clips need no subtree pixels at all. A subtree blur still needs
   them; what paths buy is resolution and damage, not avoidance.
3. **A neighbourhood effect breaks Spinext's damage rule.** A pixel's
   value depends on the scene at that pixel only (SPEC §7, informative);
   with a blur it depends on a neighbourhood, so damage grows by the
   kernel's reach and by the effect's bounds.
4. **Backdrop effects are a different animal** in damage, passes and
   trust, and belong only in the compositor.

### 5.1 The table

"Pixels?": must the subtree be materialized. "Paths help": what knowing
geometry saves. All entries in the last four columns are *(inference)*
unless cited.

| Class | Damage | Retained coverage | Pixels? | Paths help | May live |
|---|---|---|---|---|---|
| Group opacity | The group's bounds, on a change of alpha | Valid; only blending reruns | No (SPEC R40: a per-pixel stack). Others need a buffer unless children cannot overlap (FF §5; CH §2) | Already: no buffer at all | Picture, node, compositor |
| Clip: rect, rounded rect, path | Old and new clip bounds, cut to content | Content valid; one clip raster | No (SPEC R48) | Any path at the price of a rect; one rule for all shapes, error bounded at doubly-crossed pixels (SPEC R48 note) | Picture, node |
| Colour matrix, blend mode on a group | The group's bounds | Valid | Yes if done around the renderer: the group becomes an image first | Nothing | Picture (if the renderer has it); node only as an image pass |
| Shape shadow (rect, rounded rect, path) | Caster bounds moved by the offset and grown by 3 sigma, old and new | Valid; the content is untouched | **No.** Caster coverage only, one channel; nothing for rounded rects (SP §3; AN §3) | Everything: this is the case an image compositor cannot do without the client's help (FC §2: the explicit shadow path) | Picture, node; compositor for window shadows |
| Subtree blur, subtree drop shadow | In: any damage inside. Out: that damage grown by the reach at every level, within the effect's bounds. Chrome expands damage for pixel-moving filters (CH §8); the Effects API redoes the whole effect (F7 §1c) | Valid, and reused to re-render the input | **Yes**, the whole subtree within input bounds; a drop shadow needs alpha only | Rasterize at the blur's working scale instead of full size then halving (about 4 or 5 passes against 7 at sigma 20, untested; F7 §7); re-render only damaged tiles (SPEC R44); thin strokes and small text at 1/8 scale are the risk | Node, compositor; inside a picture only as a sub-picture |
| Backdrop blur | Its whole region when anything beneath within reach changes (CH §8; FF §5); HWUI gives up and always repaints (V2#8) | Valid, but the frame must be split into "beneath" and "above" | **Yes**, and of others' content: the region grown by the reach, not the frame | Only the region is needed, and at the blur's scale; occlusion by an opaque panel cannot skip what is beneath it | Compositor only |
| Hole punch, replace blend | The layer's bounds | Valid | No | A rounded hole is a clip raster | Node (as a layer's blend), compositor |
| Elevation shadow from a light | As shape shadow, with bounds from height and light | Valid | No | The caster path is the client's background shape (BG) | Compositor (the lighting stage) |

### 5.2 The four common ones

**Group opacity.** Spinext is the only system in this study where it
costs no intermediate image and no heuristic: the kernel keeps a small
stack per pixel and scales a group's buffer once (SPEC R40), to depth
32 (R13). The exemplars' whole apparatus (Flutter's inheritance rules,
Android's overlap flag, Chrome's two-layer test, Impeller's peephole;
section 3.5) exists to avoid a layer that Spinext never makes. The API
consequence: group opacity is a node property with no tier and no
fallback. What is unknown is its cost on a tile-based phone GPU, where
the composite is a compute kernel writing a storage buffer and no
render pass exists to be split (VKF §3.9); and the one scene measured
has 2,437 of 2,606 groups below full opacity, which defeats occlusion
skipping (GSF §10; Metal, desktop).

**Rounded clip.** A clip is a raster like any other (SPEC R13, R48), so
"rounded" is not a special case and needs no fast path: the things
exemplars restrict (one rounded clip a quad, no nesting, translation
only; CH §3) do not apply. A clip that is a whole-pixel rect lowers to
clip rects exactly (SPEC P5). Two costs remain: the coverage product is
approximate where a clip edge and a content edge cross the same pixel
(SPEC R48 note), and a clip set by one component over another's subtree
is a group spanning sessions, which the contiguity rule (R15) permits
only if a session's instances stay consecutive *(inference)*.

**Drop shadow.** Three different things share the name, and the API
should keep them apart *(inference from sections 2.3, 3.5)*:

| Kind | Needs | Cost class | Who |
|---|---|---|---|
| Shadow of a rounded rect | radii, offset, sigma, colour | one analytic draw | Skia, Impeller, Vello, SurfaceFlinger, all 9 sites |
| Shadow of a path | the caster's coverage, blurred; one channel | a small blur of one raster, kept across colour, offset and opacity changes | Core Animation's shadow path; Chrome's nine-patch |
| Drop shadow of a subtree | the subtree's alpha | as a subtree blur | CSS `drop-shadow`, Skia's filter |

The first two never touch the subtree and cover every common use (F1
summary). To keep effect logic out of the renderer, the blurred image
is made outside it and placed as an image layer under the caster; the
analytic rounded-rect form is a fragment of the stage that composites
images, not a paint the renderer must know *(inference; a drop-in
renderer then needs nothing)*. Inset shadows have no fast path even in
Skia (F4 §2) and are left out.

**Backdrop blur.** It is the one common effect that Spinext's structure
resists *(inference)*: the surface is written once by a compute kernel
(VKF §3.9), and a backdrop effect needs the frame beneath a panel
finished, read, filtered and then drawn over. That is two renders with
a blur between, the same split every exemplar pays (F2 §3b; ID
"Backdrop filters"), with the difference that only the panel's region
grown by the reach need be rendered for the first. Its retention is the
weakest of any class: valid only while nothing beneath changes, which
under scrolling content is never (V2#8; CH §8). SurfaceFlinger's answer
is to allow a stale or late blur (AN §3); nobody else's is better.

### 5.3 Fit with the Effects API's shape

| Its property | Fit for vector content | Note |
|---|---|---|
| Attached to a transform, over all descendants | Fits | The same attachment as a group; an effect is a group whose close step is a pass *(inference)* |
| One kind a transform, nested to depth 8 | Fits | Spinext's groups nest to 32 (SPEC R13); effect depth should be far lower, since each level is a target |
| Group opacity applied once to the output | Fits, and is native | SPEC R40 |
| May render as unmodified input | Fits for blur; **not for clips and opacity**, which are meaning, not decoration | So clip and opacity are not "effects" in this sense *(inference)* |
| Retention keyed on input and parameters separately | Fits better: the scene graph knows which node changed, so a program blurring its own content need not redo everything | F7 §7 (inference there) |
| Screen-space outputs, display-sized targets | Does not carry over | Wanted there for scan-out; here an effect's output can be small, in its own space, and survive a whole-pixel move (F7 §7) |
| Sigma one number an axis; quarter turns only | Does not carry over | Under a general 2×2 a blur is an ellipse; the API must say in which space sigma is given |
| No shadow, no backdrop, no one-channel path | A gap, not a conflict | These are the common cases (F1) |

### 5.4 Trust between components

Rules as F6 §1 orders them, with what was re-checked. Rule 7's
embedding case is a deduction from a draft's rule about root elements,
not a specification (V2#6).

| Rule | Precedent | For a Vector API *(inference)* |
|---|---|---|
| Fixed kinds may cross a trust line; programmable ones may not | Android: every custom compositor shader needs the framebuffer-read permission (V2#5). Chrome drops filter graphs on cross-origin frames (V2#4). Windows, Wayland: closed sets (F6 §1 †) | Closed kinds on any node that can have another session beneath it |
| The result goes to the display only | Windows' backdrop brush (F6 §1 †) | No readback of an effect's output; captures may omit effects |
| Limit how many | Android honours the front-most 10 unprivileged blur requests, counted by region (V2#5); the attack it answers recovered 0.6 to 2.1 pixels a second (F6 §1 †) | A hard, stated count of *passes*, in the API, not a tuning value |
| The system may drop the effect | Effects API fallback (FC §1.5); Android's kill switch (AN "Fast path") | Fallback in the contract for blur and backdrop |
| Time must not depend on pixels; damage is a channel | CSS filter timing rules (FC §3.1); GPU compression attacks (F6 §1 †) | Fixed-cost kernels. **Reusing a kept blur when nothing beneath changed tells an owner who can time frames that it changed**; no source weighs this for a compositor cache (F6 §1, inference there) |
| Clip to the owner's shape; an embedded party's backdrop stops at its own root | SurfaceFlinger's blur regions; the backdrop root (V2#6, as a deduction) | A backdrop region never exceeds its node's clip |

**An ancestor's effect and a sibling's backdrop differ** (F6 §1,
inference there). An ancestor already decides whether and where its
child appears, so an effect over a subtree adds little power: this is
the Effects API's case. A backdrop reads what a party that agreed to
nothing drew: this is Android's case, and where the attacks are. Hence
the two gates of decision 4. The Effects API gates the owner and has no
text on what the owner may learn or on a count (F6 §1 †).

### 5.5 Meeting 2.5D lighting and shadows

All *(inference)* from BG and the tables above.

- **The lighting plan's shadow is not a drop shadow.** The two share a
  caster, the opaque background shape in the picture path
  representation, and nothing else. The plan's shadow (BG; OQ-26) is
  the caster's outline projected from a point light onto each lower
  plane: sharp-edged, scaled and translated by the heights, cut to the
  plane it falls on, and possibly nowhere near the caster on screen.
  It needs no blur and no image: it is a fill of a known path used as a
  mask for that light, and where a light moves sideways it only
  translates. Its damage is wherever it lands, so bounds "grown by the
  offset and 3 sigma" (section 5.1) do not describe it.
- **What the two could share is a soft edge.** For a light with an area,
  a flat caster and a parallel receiver, the shadow is the projected
  coverage convolved with the light's shape scaled by the height gap,
  so one blur width serves a whole caster and receiver pair. That is
  the "shadow of a path" of section 5.2 at another transform. It is
  exact for any number of casters on one plane, blurred as one shape;
  for casters on two planes the product of their shadows errs by at
  most a quarter, and only where both soft edges overlap. *(derived in
  `design/022-effects.md` section 3c; no source in the notes)*
- **Lighting already forces the structure effects need.** It composes
  around the renderer, as passes over rendered output (BG), so each
  plane is an image by then. Subtree effects inside a plane run before
  lighting, on unlit colour; the plane's image is their natural level
  two.
- **A backdrop blur across planes reads lit output**, so it belongs to
  the lighting stage, after shadows on the lower plane. An effect
  inside a plane cannot see other planes.
- **Clipping to the background shape bounds every effect's output**:
  a blur inside a lifted client cannot spill past its caster and break
  the scene's shadows. That is the trust rule "clip to the owner's
  shape" arrived at from the lighting side.
- **Open:** whether a blurred plane casts the shadow of its shape or of
  its blurred alpha; whether soft edges are wanted in the 2.5D scene at
  all, and if so whether a one-channel blur kept for the 2D case serves
  the projected one (same coverage, different transform and width).

---

## 6. API-shape options

**Conclusion: B, with A's properties for the local class and D confined
to pictures.** The options differ less in what they draw than in what
they promise: A and B let the implementation know every pipeline and
every bound in advance; C keeps that for a larger set; D gives it up.

| | A. Fixed node properties | B. Closed kinds as effect objects | C. Closed-library graph | D. Open graph, client shaders |
|---|---|---|---|---|
| Shape | Each node has opacity, clip, shadow, background blur fields; a fixed application order | An effect object of one kind on a node; chains by nesting to a depth; fallback to input | A DAG or chain built from a fixed library, parameters declared animatable up front | Arbitrary filter DAG, runtime shaders, save-layer with any paint |
| Expresses | The four common effects; one of each a node | The same, plus order by nesting and new kinds without new node fields | Compositions (blur then colour, masks, blends) | Everything in section 2 |
| Cost to the implementation | Lowest; every case can be special-cased; pipelines known | Low; a target a nesting level; pipelines known; bounds stated a kind | Bounds, damage and precompilation over combinations; pass count set by the client | Pipelines unknown until use (SP "Graphite's answers"); bounds and timing depend on the client's program; no trust story |
| Cost to clients | Order fixed; anything else is drawn into pixels by the client | One kind a node means extra nodes | Little | None |
| Who chose it | SurfaceFlinger; Core Animation on iOS; Android's node properties; Flatland with a smaller set (AN §3; FC §2.1; AN §1; FC §1.1) | The Effects API; Flutter's layer operations; Chrome's shorthand filter list (FC §1.5; FF §1; CH §1) | Windows' composition effects (F6 §6 †); Vello's sparse renderers, linear chains (VE §1); CSS shorthand chains (FC §3.1) | Skia; SVG filters; Android's filter DAG inside an app; SurfaceFlinger's shader, behind a permission (SL §2; FC §3.1; AN §1; V2#5) |
| Across a trust line | Yes | Yes | Only with a count and fixed-cost kernels | No (section 5.4) |
| Retention | Implementation's choice a property | Two levels an effect, as section 4.2 | A level a graph node, or only at the ends | Client's problem; exemplars keep nothing (V §3.1) |

### How each looks as a Vector API behind a gate

For OQ-50; a sketch of shape, not a design. All *(inference)*.

| | Objects | What a client retains | Under the gate |
|---|---|---|---|
| A | Picture (paths, fills) as content; node fields `opacity` (group), `clip` (a path), `shadow` (caster path, offset, sigma, colour) | Pictures and paths, by id; the server keeps their rasters | One flag for vector content; a second for `background_blur` (region, sigma) |
| B | As A for opacity and clip, plus `CreateEffect(kind)` and `SetNodeEffect`, kinds blur, drop shadow, colour matrix; later backdrop blur | The same, plus effect objects with sticky parameters | Vector flag; effects flag as today's; backdrop under a stronger one, with a count |
| C | As B, plus `CreateEffectGraph` over library nodes and named animatable parameters | Graph objects | As B; graphs only for sessions that cannot have foreign content beneath |
| D | Picture-level save-layer with filters, and shaders | The client's own programs | Never on a node; inside a picture only, and only if the renderer in use has it |

**A layered reading of the pick.** Tier 0, every vector session:
pictures, group opacity, path clips, shape shadows; all local or
analytic, none needs a target, all exact under SPEC. Tier 1, gated as
the Effects API is: blur and subtree drop shadow as kinds on a node,
depth-limited, droppable. Tier 2, more strongly gated: backdrop blur as
a region. This is BG's "capability tiers as fast-path guarantees"
applied to effects: a tier 0 session cannot cause an offscreen target,
by construction.

**Where the pick is weakest.** Tier 0's shadow is cheap only if the
compositing stage can draw an analytic rounded-rect shadow or keep a
one-channel blur; with a drop-in renderer and no such stage it becomes
a client-drawn bitmap, which is option A's fallback everywhere else
(Flatland's clients today; V2#10).

---

## 7. What would settle the open points

**Conclusion: the API shape can be chosen now; the nesting depth, the
default blur algorithm and whether analytic special cases are worth
their code cannot, and all three wait on one number nobody has: the
cost of a dependent pass inside a frame on a phone.**

### 7.1 Small measurements possible here (Metal, one Apple GPU)

Each result would be about that GPU and Metal only (D-103).

| # | Measurement | Settles |
|---|---|---|
| M1 | Subtree blur two ways at sigma 5, 20, 80: render at full size then halve; rasterize directly at the working scale. Time, pass count, and difference from a reference Gaussian, on text and thin strokes | The one vector-specific claim about blur (F7 §7); section 5.1 |
| M2 | Re-blur after a one-glyph change under a blur: whole effect against damage grown by the reach at each level | Whether partial re-blur is worth its bookkeeping |
| M3 | Shape shadow three ways: analytic rounded rect; one-channel blurred coverage kept and re-placed; nine-patch. Time a frame under animated offset, colour, sigma | Decision 3; which form tier 0 ships |
| M4 | Backdrop: one frame as two renders with a region-limited first render, against one render; with the panel static and with content scrolling beneath | The real cost of the split in this renderer; decision 4 |
| M5 | Group opacity depth: frame time against stack depth and group count on a UI-like scene, not the map scene | Whether "free" holds at depths UIs use (GSF §10 covers one scene) |
| M6 | Kept output in effect space under scripted animation (fade, whole-pixel slide, fractional slide, radius change): hit rate and shimmer | Decision 5; the key's definition |
| M7 | Desk work: target bytes per effect at phone sizes against a 128 MiB storage binding (VKF §3.8) and against display-sized targets (10.4 MB each) | Whether small effect-space targets or an atlas are needed |

### 7.2 Measurements that wait for an Android device

None is available to the project; every Android fact above is what a
driver advertises, what code says, or what someone else measured (VKF
§9.1). The local timings (F8 †) cover one pass a frame at one frame in
flight and never a second pass, a load, a sampled offscreen layer, a
blur, a destination read, MSAA or compute.

| # | Measurement | Devices | Settles |
|---|---|---|---|
| A1 | Marginal time of a second and a third render pass in a frame, each sampling the last, at small and full size, with store and with load | Mali, PowerVR, Adreno | "What changes it" first bullet; nesting depth; H4 |
| A2 | A blur chain as the Effects API runs it (3 to 13 stored passes) against its modelled 0.8 to 0.9 ms | the same | Whether the model's 0.03 ms a pass is within a factor of 3 |
| A3 | A compute dispatch between render passes (our composite is compute): does it cost a pass boundary | the same | Whether effects around a compute renderer pay twice |
| A4 | Destination read by tile-image extension, input attachment and copy; Impeller distrusts the second on PowerVR without a stated reason (VKF §3.9) | Mali, PowerVR | Backdrop colour effects without a split |
| A5 | An opaque panel turned into a blended one over busy content (F8 §4 † found blending 5.8× on Mali across eight layers, single source) | the same | The hidden cost of any effect that makes a layer translucent |
| A6 | First use: pipeline and target creation in the frame against ahead of it | the same | The F5 inference that stalls are allocation, not compilation |
| A7 | Energy for a static blurred panel at 60 and 120 Hz with and without kept output | any | Decision 5's (b) against (c) |

### 7.3 Not established, and not measurable by us

- Frequency of effects a frame, by area, in native apps (F1 "Looked for").
- Whether Graphite is live on shipped phones (F6 §3 †; V §4).
- That the missing raster cache caused Impeller's regressions on
  low-end Vulkan phones (V §4).
- Any Skia-against-Impeller comparison on one phone and one API after
  2024 (V#2; V2#2).
- Every cost of the Effects API: the patches contain no measurement
  (V2 "Not settled").
- What Forma offers for groups, opacity and clips: not examined in this
  study; section 5's first conclusion assumes only "render a scene
  fragment into a target".
- WebRender, which the gap pass flagged as outside the charter (GP §F, closing note).
