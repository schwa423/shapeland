# Findings: a cartoon side scroller on Spinext, or on textured meshes

Status: Findings (2026-12-21)
Charter: [spinext-applications.md](spinext-applications.md), study C (D-94) ·
Gathering notes: [spinext-applications-notes/c-scroller.md](spinext-applications-notes/c-scroller.md) ·
Nothing was built or timed for this study

## Summary

**For a cartoon platformer in general, textured quads and skinned meshes stay
the better engine. Spinext fits one kind: flat-colour vector art, an Apple GPU
(Metal only), 1080p at 60 Hz.** There five retained parallax layers and eight
rigid-part characters rasterized every frame are estimated at 3.4 to 4.5 ms
back to back on the M1 Max (7 to 12 ms at a 60 Hz pace: the GPU clocks down):

1. **Parallax.** A raster (a fill rasterized once and kept) sits at
   whole-pixel offsets only; a fractional offset is a new raster. Layers are
   snapped, kept once per subpixel phase, or made again (5.7 to 7.8 ms).
2. **What changes shape, scale or angle is rasterized again**, at 2.5 to 3.0
   ns a piece (one per pixel row or column a line crosses). A continuous zoom
   makes that everything: 10 to 12.5 ms in the heavy set.
3. **Compositing follows candidates** ((instance, 16 × 16 tile) pairs), 10 to
   14 ns each: 7 to 8 ms for a layered 4K backdrop, so 4K at 120 Hz is out.

The hybrid is the engine worth designing: Spinext rasterizes layers and
characters at the current scale; a compositor of cached images moves them.

## Conventions

[M] measured, with file and table; [R] read (file, rule or line); [I]
inferred, arithmetic given; [W] read on the web for this study (URL); [A] an
assumption of this study, not sourced. Machine for every [M]: M1 Max. VS and
VS2048 are `spinext/reports/data/vello-scenes{,-2048}/a/summary.tsv`, the
`bench/...` (first preparation) and `bench-second/...` (second preparation)
blocks without markers; G7 is `spinext/reports/gpu-transform-g7.md`; S4
`spinext/reports/s4-metal-performance.md`; GL `spinext/reports/gpu-levels.md`;
LC `spinext/reports/level-crossing.md`; FND
[spinext-gpu-scaling-findings.md](spinext-gpu-scaling-findings.md). "Back to
back": frames one after another, the GPU never idle. "Paced": one frame per
display period. Pairs of figures are low then high.

## 1. What a game can say to Spinext

- **Fill, raster, instance** [R, `spinext/SPEC.md` R10 to R12]. A fill is a
  path, a fill rule and a 2 × 2 transform; under the second preparation
  (R19b: the path's flattened points are kept and transformed exactly) also a
  translation t in f64 pixels. An instance places a raster at an offset "of
  whole pixels", with one colour, an opacity and a clip rectangle; placing a
  raster "never changes it" (R11).
- **So a fractional offset is a new raster.** design/003 lists "reusing a
  raster at a fractional offset" as a non-goal [R, `design/003-spinext.md`
  lines 45-46]; a whole-pixel offset is exactly the moved fill (P2). The
  measured price: a fractional-pan frame costs what a zoom frame costs. Tiger
  1280 × 800: move 0.83 ms; fractional pan 2.66 ms (first preparation) and
  1.95 ms (second). Tiger 2048²: 1.99; 5.06 and 3.82. Paris 1280 × 800: 4.42;
  63.6 and 33.6 [M, VS, VS2048 `frame_wall`; G7 "Frames" agrees].
- **Parallax** is layers moving at different fractions of the camera's speed
  (0.7, 0.5, 0.3, 0.2, 0.1 in one engine's example, vertical factor 1 [W,
  https://docs.godotengine.org/en/stable/tutorials/2d/2d_parallax.html]), so
  layer offsets are fractional in general. Three policies:
  - *Snap.* Round each layer's offset as a whole (per layer, not per fill:
    rounding each fill opens seams [R, `design/013-spinext-demo.md` lines
    559-560]). Every frame is a move frame. A layer moving v pixels a frame
    steps ⌊v⌋ or ⌈v⌉; below one pixel a frame it hops one pixel every 1/v
    frames. On low-resolution pixel art (320 × 180, scaled by 6) users report
    that as visible, and worse with parallax [W, https://forum.godotengine.org/t/smooth-camera-in-pixel-perfect-game/112586];
    for one-pixel hops of antialiased edges at 1080p no source was found.
  - *Phase cache.* Keep one raster per (fill, subpixel phase). With a camera
    on whole pixels and factors 1/2, 1/4, 1/8 a layer has exactly 2, 4, 8
    horizontal phases, and none vertically at factor 1 [I]: no frame
    rasterizes a backdrop after warm-up and no pixel is approximated. Other
    factors, or a smooth camera: quantize the phase to 1/4 pixel (error ≤ 1/8
    pixel, 4 phases an axis). The demo's raster key already holds the phase
    [R, `design/013-spinext-demo.md` lines 198-202]; the retention layer
    "retires every raster the frame just built did not request" [R,
    `design/015-spinext-retention-layer.md` Summary], so this is a new
    retirement policy there, with no spec or kernel change.
  - *Rasterize again.* Each layer's fills get the fractional t every frame:
    section 4's "fractional" column.
- **Limits** [R, `SPEC.md` R7]: surface ≤ 8192 a side (4K fits); offsets ≤
  2^20 px (a level of about 1,000 screens at 1080p [I]); 2^20 instances.
  Many instances of one raster (tiles, pickups, particles on whole pixels,
  each with its colour and opacity) cost candidates only; another angle or
  scale is another raster.

## 2. The costs used

All [I], fitted to [M] rows, at the GPU's top clock:

| term | cost | from |
|---|---|---|
| the frame's passes (place, key sort, segment, composite) | 0.25 ms + 10 to 14 ns a candidate | VS, VS2048 `gpu_cb_plain` of move frames: Tiger 0.54 and 1.64 ms at 23.7 k and 143 k candidates, Paris 2.89 and 6.53 ms at 186 k and 641 k (FND section 2); 10 ns fits the two large counts |
| rasterize flush, per chain (≤ 2^21 pieces of bound) | 0.35 to 0.45 ms + 2.5 to 3.0 ns a piece | FND section 1 staged sums: 0.87 and 1.58 ms at 180 k and 421 k pieces (Tiger), 7.30 ms at 2.91 M in 2 chains (Paris); Glyph 0.53 ms at 41.6 k (S4 "Per-stage GPU time") |
| CPU, second preparation (rigid shape, new transform) | 0.4 to 0.6 µs a fill | VS `frame_cpu`: Paris 20,953 µs for 50,620 fills; Tiger 112 µs for 182 |
| CPU, first preparation (new path: flatten) | 19 ns a segment + 0.57 µs a fill | VS `frame_cpu`: Tiger 988 µs (46,670 segments, 182 fills), Paris 49,534 µs (1,096,346; 50,620), solved for the two terms |
| CPU per instance, and wall beyond CPU + GPU | 24 ns; 0.25 to 0.3 ms | VS move frames: `frame_cpu` 42 and 1,232 µs; `frame_wall` less `frame_cpu` less `gpu_cb_plain` |

Check [I]: the model gives 1.65 to 2.0 ms for Tiger's second-preparation zoom
at 1280 × 800 (measured 1.93) and 10.8 to 13.4 ms of GPU for Paris's (11.8).

Three cautions. (a) CPU and GPU work run in sequence, so a frame is their sum
[R, FND 7.2 D1]. (b) Paris's real flush ran 1.2 to 2.0 times its staged sum;
Tiger's did not (FND section 6). (c) **Paced frames are slower.** The GPU has
six clock levels; a light job paced at 120 Hz settles at the lowest, 3.3
times slower, within about ten frames [M, GL "Part A"]. Measured pairs, back
to back then paced at 16.7 ms [M, S4 goals 1 and 2]: retained whole surface
0.98 to 1.07 ms → 2.86 to 3.40 ms; full redraw with paths kept 1.96 to 2.89
→ 5.81 to 7.97; full redraw 2.46 → 6.40 (Glyph) and 5.62 → 9.91 (Line). So ×
1.8 to × 3.2, less for longer frames, part of it the CPU's clock and cores
(S4 "The paced full redraw's CPU time"). The level a 20% to 60% duty cycle
settles at is not known [R, GL "Not known"].

## 3. The assumption sets

No sourced count of sprites, layers or paths for a shipped platformer was
found (a forum reply credits one painted game with over 32 parallax layers
[W, https://forum.godotengine.org/t/2d-graphics-how-to-get-decent-performance/34025]).
The counts are this study's [A], sized against the Tiger (182 fills, 180,457
pieces and 115,499 edge pixels at 1280 × 800 [M, FND section 2]):

- **Backdrop** [A]: sky plus five layers, 600 fills in view, mean outline
  1,000 px, mean box 300 × 200 px, at 1080p. Pieces: 600 × 1,000 × 1.27
  crossings a pixel + 75 k segments = 0.84 M (4.6 Tigers) [I]. Candidates:
  600 × 267 tiles + 8,160 = 168 k, 21 a tile (Tiger 6 to 9, Paris 39 to 46).
- **Character** [A]: 30 bones (the count a skeletal tool uses in its own
  example [W, https://esotericsoftware.com/spine-metrics]), one part a bone,
  3 fills a part (colour, outline, shade), outline 150 px: 90 fills, about
  20.5 k pieces, 3.4 k segments, 12 tiles a fill [I].
- **Extras** [A]: 500 instances of 20 shared rasters on whole pixels.

| set | surface, rate, budget | what changes every frame |
|---|---|---|
| i | 1920 × 1080, 60 Hz, 16.7 ms | 8 characters of rigid parts (720 fills, 164 k pieces): each part's angle. Camera scrolls; no zoom |
| ii | 3840 × 2160, 120 Hz, 8.3 ms | as i; crossings double (313 k character pieces), boxes × 4 (663 k candidates) |
| iii | 1920 × 1080, 60 Hz | 20 characters whose outlines deform (1,800 fills, 411 k pieces, 68 k segments, new paths); 2,000 particles each at its own angle and scale (200 k pieces); camera zooming or rotating all the time (the backdrop's 0.84 M pieces) |
| iv | 1280 × 800, 60 Hz (a handheld's panel [W, https://www.steamdeck.com/en/tech]) | as i at 0.74 of the scale: 104 k candidates, 126 k character pieces |

## 4. A Spinext frame per set

Estimates [I] from section 2, ms. "Steady": layers on whole pixels or cached
phases, so only the last column above is rasterized. "Fractional": every
backdrop layer rasterized again too (also one frame of zoom or rotation in
sets i and ii).

| set | passes | flush | CPU | steady, back to back | fractional, back to back | budget |
|---|---|---|---|---|---|---|
| i | 2.0 to 2.8 | 0.76 to 0.94 | 0.34 to 0.48 | **3.4 to 4.5** | 5.7 to 7.8 | 16.7 |
| ii | 6.9 to 8.2 | 1.1 to 1.4 | 0.45 to 0.6 | **8.7 to 10.5** | 13.4 to 16.2 | 8.3 |
| iii | 2.2 to 3.0 | 4.3 to 5.7 | 3.5 | (none: all changes) | **10.3 to 12.5** | 16.7 |
| iv, on the M1 Max | 1.5 to 1.7 | 0.66 to 0.83 | 0.3 to 0.45 | 2.7 to 3.3 | | 16.7 |

- **Set i.** Paced, by the measured pairs for frames of this length (× 2.0
  to × 2.6): about 7 to 12 ms steady, and 10 to 14 ms fractional (× 1.8, the
  longest pair's; weaker). The nearest measured frame: a full redraw with
  paths kept of 385 fills and 41.6 k pieces at 1280 × 800, 1.96 ms back to
  back and 5.81 ms paced [M, S4 goal 1, second table]. New fills scrolling
  into view join the characters' chain. A zoom that crosses a flattening
  level (flattened paths are kept per power-of-two level, designs 017 and
  018) flattens every kept path again: on the Tiger a cold crossing takes 3.2
  and 5.2 ms against a 1.8 ms zoom frame, a returning one 1.9 and 3.5 [M, LC,
  h2 column]; here, with about 100 k kept segments, + 2 to 4 ms [I].
- **Set ii.** The passes alone take the budget. At 60 Hz the steady frame
  fits (8.7 to 10.5 of 16.7); the fractional one barely.
- **Set iii.** Nothing lasts from frame to frame, so retention buys nothing
  and Spinext pays its sorts for every piece. Where everything is made again,
  measured: the compute Vello's retransform frame of Paris is 10.4 and 11.9
  ms against Spinext's 33.4 and 45.9; on the Tiger 3.5 and 3.4 (two-valued,
  1.6 to 3.7) against 1.9 and 3.8 [M, `spinext/reports/vello-scenes.md`]: a
  renderer that retains nothing is level at this set's size and ahead above
  it. Deforming outlines also need strokes expanded on the CPU every frame
  [R, `design/003-spinext.md` lines 42-43], not measured; and a level
  crossing adds its spike to a frame with 4 ms to spare.
- **Set iv.** The 2.7 to 3.3 ms is the M1 Max's. The panel cited belongs to a
  device without Metal; Spinext's GPU backend "targets Apple GPU family 7"
  [R, `design/006-spinext-metal.md` line 560] and other GPUs are a non-goal
  [R, `design/003-spinext.md` line 40]. On an Apple phone or tablet nothing
  is measured. With a GPU k times slower the frame is 2.2 to 2.5 ms × k of
  GPU [I]: 9 to 10 ms at k = 4, 17 to 20 at k = 8; k is [A]. The fixed part
  (45 dispatches in the Tiger's flush [R, FND section 2]) does not shrink
  with the surface.
- **Overdraw.** Cost is per (instance, tile), and Spinext may stop below an
  opaque instance (R41; S4 "Render, stage-boundary sampled" counts keys
  "marked solid" and "skipped"). How far that lowers the 10 to 14 ns on a
  scene of large opaque shapes is not measured.
- **Memory** [I]. A raster stores 16 bytes an edge pixel [R,
  `spinext/crates/spinext-core/src/layout.rs` lines 215-231]: about 12 MB for
  the backdrop in view per phase, 39 MB with 1, 1, 2, 4 and 8 phases on five
  equal layers. The Tiger at 1280 × 800 is 1.85 MB of entries (2.56 MB as an
  800 × 800 RGBA8 texture): rasters of dense art are not small.

## 5. The same frame with textured quads and skinned meshes

No published frame time for a shipped platformer was found; what sources give:

- **Backdrop.** Each layer is a few textured quads; a tilemap whose sprites
  share one atlas is a single draw call, and the vendor's example scene runs
  at 13 ms a frame on an iPhone 7 [W, https://unity.com/how-to/optimize-performance-2d-games-unity-tilemap].
  Cost is pixels drawn: a GPU display list draws every pixel of every
  element, hidden or not [W, of one runtime: https://help.adobe.com/en_US/as3/mobile/WS5d37564e2b3bb78e5247b9e212ea639b4d7-8000.html].
  The one figure found: about 8 full-screen layers at 1600 × 900 cost 8.3 ms
  on an Intel HD 4000 (a post of 2016) [W, the forum post above]: 0.72 ms a
  megapixel layer, so set i's five layers would be 7.5 ms there [I]. On a
  GPU of the class Spinext needs: assumed well under 1 ms [A]; not measured.
- **Characters.** Images attached to bones; the CPU places every mesh vertex
  each frame, one transform per bone that weights it [W,
  https://esotericsoftware.com/spine-meshes]. One phone (a Nexus 4) held
  about 2,000 bones at 60 frames a second [W, spine-metrics above]; set i
  has 240, set iii 600. Parallax, zoom and rotation are a quad's transform:
  free, at any fractional offset, through texture filtering [A].
- **What it cannot do.**
  - Resolution independence: art is drawn for a resolution, 4K assets are
    named as a lot of extra work, and a sprite shown larger than its source
    has fewer source pixels than screen pixels [W, https://unity.com/blog/engine-platform/choosing-the-resolution-of-your-2d-art-assets].
  - Memory: sprite sheets took up to 16 MB a character in one shipped game
    and ruled out screen-filling bosses; the same studio's later game holds
    every character as skeletal parts, 4,600 of them in 65 MB [W, https://www.gamedeveloper.com/programming/finding-a-suitable-toolchain-for-animating-blightbound-s-2d-characters].
    Frame-by-frame art is one drawing a frame (50,000 in one game [W,
    https://unity.com/made-with-unity/cuphead]). Six layers of a level 20
    screens long are about 59 screens: 0.49 GB at 1080p (8.3 MB a screen
    uncompressed) and 2 GB at 4K, before compression and reuse [I].
  - Deformation stretches texels; a vector outline deformed stays sharp.
- **What it does that Spinext cannot:** painted and textured art, gradients,
  blend modes, shaders and lighting, every GPU and console.

Vector art at run time has precedent, with Spinext's own split: a vector
runtime's bitmap cache pays off for x and y moves only, and a rotation, scale
or alpha change makes the bitmap again (a 250 × 250 clip: about 250 KB
cached, 1 KB as vectors) [W, https://help.adobe.com/en_US/as3/mobile/WS4bebcd66a74275c36c11f3d612431904db9-7ffc.html].
One engine's vector package tessellates or renders to a texture and is
labelled experimental [W, https://docs.unity3d.com/Packages/com.unity.vectorgraphics@2.0/manual/index.html].
No frame time in a game is published for Rive's renderer or Vello [R,
[rive-renderer.md](rive-renderer.md) section 4].

## 6. What Spinext lacks whatever its speed

| missing | where | natural or foreign |
|---|---|---|
| Any GPU but Apple's; presentation to a swapchain | design/003 non-goals; OQ-24 open | Foreign to the build, not the design: a second backend of the same kernels. The largest gap for a game |
| Gradients | design/003 non-goal; OQ-25 open | Natural: "extend the paint evaluated per pixel", rasters and instances unchanged (OQ-25); byte equality across backends is the open part |
| Images, textures | the same | Natural as a paint (OQ-25, OQ-42), with texture binding and exact filtering to specify. It would also let Spinext draw cached layers itself |
| Blend modes other than source-over | R39 | Natural for a group (R40 already keeps a buffer per group); needs integer rules and a look at the opaque skip |
| Instance scale or rotation | R11, R12 | Foreign: a raster is pixels on its own grid. The design's answer is the GPU transform (design/017) |
| Strokes | design/003 non-goal | Natural for the caller (expand once for rigid parts); a per-frame CPU cost for deforming ones |
| Blur, glow, soft shadow, distortion | design/003 non-goal | Foreign: the tile kernel sees one pixel's stack. They belong to a compositor above |
| Lighting, materials | OQ-26 open | An experimental paint stage at best; cannot be byte-exact |
| More than 8 bits a channel; linear-light blending | R5, R6 | Foreign to the byte-exact rule as written |

Present and useful: group opacity, nested 32 deep (R13, R40); path-shaped
clips on groups (R48); per-instance colour, opacity and clip rectangle;
damage rectangles (R42 to R44); exact-area antialiasing at any scale.

## 7. Hybrids

- **H1. Layers as cached images under a compositor.** Spinext renders each
  layer into its own image, at the current scale, only when its content
  changes; a compositor draws the images as quads at fractional offsets and,
  during a zoom, scaled: the project's Flatland-shaped scene graph one level
  up. A layer is rendered again when the zoom leaves its level (as designs
  017 and 018 key flattened paths), so an image is magnified by less than 2
  before it is replaced, one layer a frame if need be [I]. Scrolling damages
  a strip, one tile column a layer at 10 px a frame (a 640 × 400 damage frame
  is 0.70 to 0.75 ms [M, S4 goal 2]). Needs: several targets a renderer
  (today one [R, `design/012-spinext-retention.md` inventory]), a transparent
  background (R14 allows it), the hand-off to a texture (OQ-24), scrolling
  inside an image (study A). Costs: filtered edges are softer, and layer
  images are back in memory (8.3 MB each at 1080p, 33 MB at 4K).
- **H2. Spinext for characters only**, over a conventional backdrop (any art
  style). Set i's characters alone: flush 0.76 to 0.94 ms, passes about 0.4
  ms, CPU 0.35 to 0.5 ms: about 2 ms back to back, 5 to 6 ms paced [I, the
  Glyph pair above]. It buys what section 5 says meshes lack for characters:
  no sheet memory, sharp deformation, any scale. Needs the same hand-off.
- **Others.** Spinext for backdrops only, under skinned meshes, keeps the
  parallax question and so becomes H1. The phase cache (section 1) is the
  hybrid inside Spinext: it removes parallax's cost, nothing of zoom's.
  Image paint (OQ-25) is H1 with Spinext as its own compositor, furthest off.

## 8. Verdicts

| set | verdict | conditions | largest uncertainty |
|---|---|---|---|
| i, 1080p 60 Hz | **Fits with conditions** | Flat-colour art; an Apple GPU of the M1 Max's class; layers snapped or phase-cached (the fractional frame fits too, with little to spare when paced); rigid parts on the second preparation | The paced multiplier (× 1 to × 3.3); then this study's counts: no game-shaped scene has been rendered |
| ii, 4K 120 Hz | **Does not fit** (4K 60 Hz: fits with set i's conditions and snapped or cached layers) | A GPU twice the M1 Max's, or half the candidates | Candidates a tile of a real backdrop, and what the opaque skip saves |
| iii, heavy animation | **Fits with conditions and no margin**; not a use for Spinext | 60 Hz and 1080p only; level crossings prepared ahead (not built [R, `design/018-spinext-level-crossing.md` Summary]) | The real flush against the staged sum (× 1.2 to 2.0 on Paris); stroke expansion on the CPU |
| iv, handheld or phone | **Does not fit today** | A backend for the device; then the measurement | The slowdown k, and the fixed cost of the dispatches on a small GPU |

Set i at 120 Hz: 3.4 to 4.5 ms fits 8.3 ms only if the GPU holds a high clock
at that duty cycle; not known.

## 9. Proposals, ranked

1. **A game-shaped block in the timing harness.** N layers of kept fills with
   scroll factors 1, 0.7, 0.5, 0.3, 0.2, 0.1 under a scripted camera; M rigid
   fills given a new angle each frame (second preparation); K fills given new
   paths (first preparation); policies snap, phase cache and rasterize-again;
   with and without a zoom, level crossings in their own rows; 1920 × 1080
   and 3840 × 2160; back to back and paced at 16.7 and 8.33 ms; rows as the
   bench blocks plus pieces, candidates, chains and raster bytes. It replaces
   section 3's [A] counts and tests section 4: set i's verdict is false if
   the steady frame is over 6 ms back to back or 14 ms paced.
2. **The GPU's clock at a game's duty cycle.** GL's probe at 10% to 80% duty
   at 60 and 120 Hz, then proposal 1's block with a deadline declared to the
   system (a work interval, S4 "What would lower it") and with a keep-warm
   job. It decides whether × 1 or × 3.3 applies, the largest term in every
   verdict; FND's S1 and S2 ask the same inside a frame.
3. **The phase cache as a retention-layer policy** (kept rasters retired by
   age or byte budget, not by the last frame's requests). Measure hit rate,
   raster bytes and frame time against snap and rasterize-again in proposal
   1's block; and judge by eye, in the demo, a slow pan snapped, at 1/4 pixel
   and exact. If snapping looks right at 1080p, the cache is not needed.
4. **A design for H1** in the Shapeland scene graph: per-layer targets, strip
   damage, level-gated re-rendering, the texture hand-off. Its measurement:
   five 1080p targets, a 16-pixel strip damaged in each and one character
   target redrawn every frame, against proposal 1's single surface; and a
   zoom with each layer re-rendered at its level, against rasterize-again.
5. **Linear gradients as a paint (OQ-25)**, the smallest step that widens the
   art style. Its measurement: a throwaway composite kernel evaluating a
   gradient per pixel per key (ns a candidate against today's 7 to 14), and
   whether `cpu`, `simd` and `metal` can agree byte for byte on it.

FND's per-tile redesign (its D2) would change section 2's flush and move
terms; these estimates should be redone if it is built.

## 10. Not determined

- Any frame of a game-shaped scene; every count in section 3; the paced
  cost at a game's duty cycle, at 60 or 120 Hz.
- Whether whole-pixel snapping of slow layers is visible at 1080p or 4K.
- The conventional frame's cost on current hardware; sprite, layer and
  draw-call counts of shipped platformers; whether any of them rasterizes
  paths each frame (the engine described as built on animated vector graphics
  has no run-time detail there [W, https://en.wikipedia.org/wiki/UbiArt_Framework]).
- Spinext on any GPU but the M1 Max's; stroke expansion per frame; the opaque
  skip's effect on a layered backdrop; raster bytes of a real scene by layer.

## 11. The notes, checked

Found right against the file or page cited: G7's and `vello-scenes.md`'s
frame tables; scene sizes; FND's figures; S4's paced tables; R7, R10 to R13;
design/003's non-goals; the chain and sorter sizes; the Rive lines; the Spine,
Godot, Unity, Blightbound, Cuphead, Ori (MCV), Adobe, Vello and Rive pages.

Found wrong, superseded or incomplete:

- 1.3, "Prepare (flatten) CPU: Tiger about 0.65 ms, Paris about 20 ms":
  design/013's early estimate. Measured `prepare_wall` of a first-preparation
  zoom frame: 0.87 to 0.89 ms and 42.5 to 43.7 ms [M, G7 "Where the time is";
  VS]. About 21 ms is the second preparation's whole CPU time on Paris.
- 1.2, the performance state as favoured but not conclusive: GL, which the
  notes do not cite, measured six probe levels matching the GPU's six
  frequencies and a paced light job settling at the lowest.
- 1.1 gives Paris's retained zoom as 48.3 ms (G7) and as 33.4 ms
  (`vello-scenes.md`) without saying the second is the later build. 1.2's
  move frames of 1,430 to 1,967 µs are from a program whose wall times run
  1.6 to 2.3 times high [R, `design/012-spinext-retention.md` lines 103-106].
- 1.4, two items left open there: `SPEC.md` is normative and has path-shaped
  group clips (R13, R48), added by design/005 after design/003; the tile size
  is R42, T ∈ {4, 8, 16}, 16 the fastest on 9 of 10 block kinds [M,
  `spinext/reports/tile-sizes.md`].
- 2.5, the encyclopedia page said to call technical details sparse: no such
  sentence on the page as read. 2.2, art authored at about twice the target
  resolution: not confirmed; the page advises a higher resolution, no factor.

Not checked: pages the notes mark [S] (search summaries), which this document
does not use; the notes' Scaleform, Klei, Live2D and DragonBones items.
