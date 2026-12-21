# Study C gathering notes: a cartoon side scroller on Spinext, or on textured meshes

Gathering only; no conclusions. Tags: [R] read in this repository (file, table or
line), [W] read on the web (URL; date if the page showed one), [S] a search
engine's summary of a page I did not open (weaker; marked), [U] could not verify.
Charter: `research/spinext-applications.md`, section C. Machine for all
measurements: M1 Max (`research/spinext-gpu-scaling-findings.md`, Conventions).

## Part 1. This repository

### 1.1 Frame times by frame kind

Frame kinds (`design/012-spinext-retention.md` line 92; `design/013-spinext-demo.md`
lines 24, 343): move = whole-pixel offsets change, rasters reused; zoom, rotate,
shear, fractional pan = "transform change", every fill in view re-prepared and
re-rasterized.

`frame_wall`, microseconds, medians of 16 per-run medians, first preparation
("first": flatten every frame) against second preparation ("second": flattened paths
kept on the GPU) [R, `spinext/reports/gpu-transform-g7.md`, table "Frames"]:

| unit | kind | first | second |
|---|---|---|---|
| Tiger 1280x800 | move | 822 | 824 |
| Tiger 1280x800 | zoom / rotate / fracpan | 2,689 / 2,691 / 2,625 | 1,865 / 1,868 / 1,850 |
| Tiger 2048x2048 | move | 1,998 | 2,086 |
| Tiger 2048x2048 | zoom / rotate / fracpan | 5,118 / 5,122 / 5,053 | 3,884 / 3,863 / 3,836 |
| Paris 1280x800 | move | 4,364 | 4,376 |
| Paris 1280x800 | deep-move | 986 | 984 |
| Paris 1280x800 | zoom / rotate / fracpan | 66,742 / 66,766 / 66,622 | 48,320 / 48,832 / 47,540 |
| Paris 1280x800 | deep-zoom | 11,634 | 10,420 |
| Paris 2048x2048 | move | 8,150 | 8,125 |
| Paris 2048x2048 | deep-move | 2,535 | 2,580 |
| Paris 2048x2048 | zoom / rotate / fracpan | 82,235 / 82,654 / 81,129 | 60,749 / 61,250 / 59,848 |
| Paris 2048x2048 | deep-zoom | 13,250 | 12,301 |

- "deep" blocks: zoomed far in, so fewer fills are in view [R, `spinext/reports/retention-layer.md`
  lines 16-17 name the blocks; the "fewer fills" meaning is my reading, not stated there] [U].
- Scene sizes: Tiger 182 fills, 8,180 path commands, no translucent group; Paris 50,620
  fills, 1,060,964 path commands, 2,437 translucent groups [R, `spinext/reports/vello-scenes.md`
  "What is measured"]. Segment, piece, entry counts per scene and surface size: table in
  `research/spinext-gpu-scaling-findings.md` section 2 (Paris 1,096,346 segments and
  2,908,347 pieces at 1280x800; Tiger 46,670 and 180,457).
- Full redraw, `metal`, 1280x800 / 2048x2048, Tiger 2.70 / 5.15 ms, Paris 63.3 / 82.6 ms;
  retained zoom, Tiger 1.93 / 3.83 ms, Paris 33.4 / 45.9 ms [R, `spinext/reports/vello-scenes.md`
  both result tables]. Paris at 2048x2048: GPU share 28.7 ms of the full redraw, 24.1 ms of
  the retained frame (same file).
- Same table, other renderers on Paris 1280x800 (wall ms): `vello_cpu` 8 threads 31.1,
  `vello_hybrid` 58.7, compute Vello full 29.1, compute Vello retransform 10.4 [R, same file].
  Tiger: `vello_cpu` 8 threads 0.70, compute Vello 3.64 (two-valued, 1.6 to 3.7 ms).
- The 60 fps budget is 16.7 ms. Frames at or under it in the tables above: Tiger every
  kind and size; Paris move at both sizes; Paris deep-move and deep-zoom at both sizes.
  Paris zoom and full redraw are above it (see rows).
- Per-pass GPU time of a Paris move frame, microseconds, 1280x800 then 2048x2048 [R,
  `research/spinext-gpu-scaling-findings.md` section 1]: place 712 / 1,839; key sort
  185 / 223; segment 121 / 136; composite 2,025 / 4,500; unsampled command buffer
  2,886 / 6,527. Tiger: place 150 / 389; sort 142 / 158; segment 43 / 43; composite
  321 / 1,311; command buffer 543 / 1,638. Composite grows with area (x 4.1 on Tiger).

### 1.2 Glyph, Line, Paragraph scenes (window-sized UI-like scenes, 1280x800)

Scene sizes [R, `spinext/reports/s4-metal-performance.md`]: Glyph 385 fills, 11,693
segments, 41,609 pieces (line 935). Line and Paragraph counts not collected here [U].

| frame kind | cost | source |
|---|---|---|
| Retained, whole surface (nothing changed) | 0.98 to 1.12 ms wall in place, six scenes; render command buffer 0.69 to 0.78 ms | `design/012-spinext-retention.md` line 143 area, cites s4-perf goal 2 |
| Retained, 640x400 window | 0.70 to 0.75 ms | same |
| Move (scroll, drag) | 1,430 to 1,967 us wall; place 152 to 343 us, sort 232 to 375 us | same, cites s4-timing item 1 |
| Typing step | 533 to 1,102 us wall | same |
| Full redraw, first preparation, with copy back | Glyph 2.46, Line 5.62, Paragraph 5.86 ms back to back; 6.40, 9.91, 10.49 ms paced at 16.7 ms | `s4-metal-performance.md` "design/007 goal 1" table |
| Full redraw, paths retained | Glyph 1.96, Line 2.85, Paragraph 2.89 ms back to back; 5.81, 7.26, 7.97 ms paced | same, second table |
| Glyph reference (`vello_hybrid`) | 4.61 ms back to back, 7.29 ms paced | same |

- The paced (16.7 ms cadence) figures are 2 to 3 times the back-to-back ones. The
  repository's finding: the data "favours" a GPU performance-state effect (the GPU clocks
  down when it is lightly loaded between frames), four counts, none conclusive; one
  calibration probe read five discrete values, x 1 to x 3.3 [R,
  `research/spinext-gpu-scaling-findings.md` section 6, lines 246-262]. So a game at a
  steady 60 Hz with light work per frame is the paced case, not the back-to-back case [I
  from that finding; no game-shaped run exists].
- A fixed per-frame cost of retained frames is about 0.7 to 1.1 ms (rows 1, 2 above); the
  `gpu-2d-state-of-the-art.md` rule 7 names "about 0.2 ms" as the target for it [R,
  `research/gpu-2d-state-of-the-art.md` line 356].
- Glyph rasterize chain about 0.5 ms of GPU (design/008 goal 3; `s4-metal-performance.md`
  line 283 onward).

### 1.3 Cost per piece and per stage (zoom or any re-rasterization)

[R, `research/spinext-gpu-scaling-findings.md` section 1, staged first-preparation flush,
GPU microseconds, Tiger 1280 / 2048, Paris 1280 / 2048]: count 40 / 72 / 610 / 1,174; scan
19 / 21 / 85 / 117; emit 135 / 276 / 2,047 / 3,850; piece sort 309 / 483 / 2,352 / 4,598;
reduce 362 / 727 / 2,177 / 5,611; sum 871 / 1,582 / 7,302 / 15,380.

- Paris zoom frame at full GPU speed about 10.2 and 21.9 ms, flush 72% and 70% of it; in
  the `bench` rows 13.1 and 28.7 ms (same section).
- The real flush ran 1.2 to 2.0 times the staged sum on Paris (section 6 table: 14.84 /
  14.61 ms against 7.30 ms at 1280x800). Tiger's real flush equalled its staged sum.
- The first preparation's piece bound is within 0.07% of the true count; chains 1 / 1 / 2 / 3
  and radix passes 4 / 4 / 5,5 / 5,5,6 (Tiger 1280, Tiger 2048, Paris 1280, Paris 2048).
- Per-element costs (ns, bytes): table "The cost model" in section 2 of the same file
  (not copied here).
- Second-preparation zoom frame: command buffer 11.8 and 24.1 ms on Paris, about 8.9 and
  17.6 ms of flush, 3.05 and 6.05 million pieces [R, same file section 1].
- Level crossing: a frame that changes the layer's power-of-two flattening level costs
  1.3 to 2.3 times the first preparation's zoom frame; Paris 1280x800 crossing 85.5 ms,
  expected about 40 ms returning and 81 to 83 ms cold [R, `design/018-spinext-level-crossing.md`
  Summary and Context].
- Prepare (flatten) CPU: Tiger about 0.65 ms, Paris about 20 ms per transform-change frame
  (first preparation) [R, `design/013-spinext-demo.md` line 343].

### 1.4 What the spec supports and does not

From `spinext/SPEC.md` (R-numbers) and `design/003-spinext.md`:

Supported:
- Fills of paths (MoveTo, LineTo, QuadTo, CubicTo, Close), NonZero or EvenOdd (R9, R10).
- A fill carries a 2x2 linear transform M (scale, rotation, shear) and no translation;
  the fractional translation must be folded into the path (R10). Second preparation (R19b):
  a level s, M and a translation t in f64 pixels applied after M.
- Instance: a raster, a whole-pixel offset (dx, dy), a premultiplied sRGB colour (four
  bytes), opacity 0..255, a rectangular clip, a group (R12). Placement never changes the
  raster (R11); a whole-pixel offset equals rasterizing the moved path exactly (P2, line 434).
- Groups with opacity, nesting depth up to 32, optional clip by another raster (a path-shaped
  clip, anti-aliased) (R13, R48). Z-order is list order; source-over only (R39).
- Damage rectangles per frame (R14, section 7).
- Subpixel unit 1/32 pixel (R2); coverage exact integer (R32).

Not supported (stated non-goals) [R, `design/003-spinext.md` lines 38-47]: gradients, images,
blur and other effects, arbitrary clip paths (note SPEC R13 does allow a raster as a group
clip; the non-goal line and the spec differ in wording, not reconciled here) [U]; strokes
(callers expand them to fills); reuse of a raster at a fractional offset (fractional moves
re-rasterize). No textures, no bitmap sprites, no blend modes beyond source-over, no
per-instance transform other than whole-pixel offset (a different scale or rotation is a
different raster); `grep` of SPEC.md for gradient, texture, image, stroke, dash, blur,
shader, mesh finds nothing.
- Colours are applied per instance (one colour per raster instance): a multi-coloured
  character is several fills and several instances (R12).
- Tile size 16 x 16 [R, task description; `research/spinext-gpu-scaling-findings.md`
  line 422 says tile lines move unless the offset is a multiple of 16].

### 1.5 Limits (SPEC R7, table, lines 53-70)

| quantity | limit |
|---|---|
| surface width and height | 1 to 8192 |
| prepared vertex coordinate | 2^20 subpixels (32768 px) |
| prepared segments per fill | 2^20 |
| instance and group clip offset | 2^20 px |
| instances per frame | 2^20 |
| groups per frame | 2^16 |
| group nesting depth | 32 |
| damage rectangles per frame | 2^16 |
| opacity | 0..255 |

- Rasterize chain: one chain per 2^21 pieces of bound; a fill whose bound exceeds 2^21 is
  chunked [R, `design/007-spinext-metal-performance.md` lines 26-33]. Sorter capacity 2^21
  keys [R, same file lines 106, 160; `design/006-spinext-metal.md` line 472]. Paris at
  2048x2048 has 5.87 million pieces (3 chains) [R, findings section 2].
- Raster and tile counts per scene: not collected into one table in the files read [U].

### 1.6 Retention design facts relevant to scrolling content

- Rasters are held in a renderer pool by lifetime of the layer (`design/012` line 164);
  a whole-pixel move changes only the instance offset. Move frames "run no flush" and
  cost key sort + composite only (findings line 53 and 422-425).
- Parallax with per-layer non-integer speeds would produce fractional offsets per layer
  per frame; the spec forces those to re-rasterize (non-goal line 45, SPEC R10). Whether
  a design could snap layers to whole pixels is a question, not a finding [I].
- Retention table "What each frame kind recomputes" with measured ranges:
  `design/012-spinext-retention.md` lines 135-150.

### 1.7 Other repository notes

- `research/rive-renderer.md`: Rive's renderer is MIT, in a repository that also holds the
  `.riv` animation runtime (line 29). Rive claims 120 fps animation with antialiasing,
  full-screen vector graphics and text, qualitative only; no benchmarks from Rive or third
  parties were found; the tree's benchmarks are CPU-side with null contexts and no results
  (section 4, lines 150-157). Approach: tessellation to patches, fragment-shader curve
  vertices, one main pass with framebuffer fetch, nothing retained across frames but caches
  (lines 145-147); "might gain": lower full-redraw cost when many instances are new or
  transformed every frame (section 5.4, line 199). It would give up retained rasters and
  damage-limited frames (section 5.3).
- `research/gpu-2d-state-of-the-art.md`: searched for game, animation, mobile, Unity, Godot,
  Flash, sprite: only line 356 (rule 7: "Neither Vello renderer retains rasters"; retained
  rasters plus damage-bounded stages "can beat both" if fixed cost per frame stays under
  about 0.2 ms). Nothing on games [R].
- Vello on Paris, same harness: compute Vello retransform 10.4 ms (1280x800) is the closest
  published-in-repo number for an every-frame analytic renderer under a moving transform
  [R, vello-scenes.md]. `vello_hybrid` and `vello_cpu` numbers in 1.1.

## Part 2. How 2D side scrollers are rendered today (web)

### 2.1 Standard sprite pipeline

- Unity tilemap guide (no date; footer 2026): a Tilemap Renderer draws sprites "in just one
  draw call" if all fit one atlas texture; a Tilemap sends fewer meshes with more geometry
  than per-sprite renderers. Its example: an iPhone 7 took 244 ms a frame with a
  per-sprite scene and 13 ms with a Tilemap; RAM 1.1 GB against 21 MB. States 16 ms
  budget for 60 fps. No overdraw discussion. [W, https://unity.com/en/how-to/optimize-performance-2d-games-unity-tilemap]
- Unity docs: a Sprite Atlas reduces draw calls; SRP Batcher may not lower draw count but
  still improves cost; sorting-order interleaving across materials adds draw calls [S,
  search summary of https://docs.unity3d.com/6000.1/Documentation/Manual/DrawCallBatching-Enable.html
  and Unity discussions threads; not opened].
- PixiJS v8 performance tips (no date): sprites batch with up to 16 textures; alternating
  sprite and graphic objects breaks batches (sprite, sprite, graphic, graphic is 2 draw calls;
  interleaved 4); blend-mode changes break batches; "sprites are the fastest way to render";
  Graphics under about 100 points are batched, hundreds of complex Graphics can be slow, so
  use sprites with a generated texture; `@0.5x` spritesheets for older devices; no fixed
  sprite-count limit given. [W, https://pixijs.com/8.x/guides/concepts/performance-tips]
- Godot importing images (docs "latest"): TextureAtlas import packs textures (2D only);
  Lossless is the 2D default, VRAM Compressed shows artifacts at lower resolutions;
  mobile and web "usually can't display textures larger than 4096x4096"; Process > Size
  Limit caps the long side. [W, https://docs.godotengine.org/en/latest/tutorials/assets_pipeline/importing_images.html]
- Typical sprite counts and draw-call counts for shipped platformers: not found as a
  sourced figure (see Not found).

### 2.2 Resolution handling and atlas memory

- Unity blog, C. Continisio, 19 Nov 2018: PC majority 1920x1080 or 1280x720, some 4K
  (3840x2160); phones from under 720 lines to 4K; author art at about twice the target
  resolution then downscale; one max resolution per project; per-platform Max Size (PC full,
  mobile half); supporting 4K "requires much more asset work"; example: a 218x175 px rock at
  100 pixels per unit on a 1080p screen is slightly blurry; pixel art is scaled by 2x, 4x, 8x;
  no atlas dimensions or per-texture memory figures. [W, https://unity.com/blog/engine-platform/choosing-the-resolution-of-your-2d-art-assets]
- Sprite Atlas Variant: one master atlas plus reduced variants per platform [S, search
  summary of Unity forum thread https://discussions.unity.com/t/2d-sprite-atlas-best-practices-guide-and-video-tutorial/1710036;
  not opened].
- Ori (GDC 2015 talk, third-party notes): sprites are rendered frame by frame from a 3D rig;
  "25 frames at 256x256 is nothing, 700 frames at 2Kx2K is bad"; baked motion blur and depth
  of field are free because sprite memory is already paid; an atlas generator uses a chroma
  key to save alpha memory (the notes' author calls the memory motive a guess). [W,
  https://zyzyz.github.io/en/2018/01/GDC2015-Animating-Ori] (secondhand notes of the talk,
  not the talk).

### 2.3 Skeletal 2D animation with meshes

- Spine "in depth" page: animation is "done by attaching images to bones, then animating
  the bones"; meshes replace rectangles with polygons; free-form deformation and weights
  allow "stretch, squash, bend and bounce"; animation data is "very small" against an image
  per frame; fewer art assets; plays in slow motion without loss; attachments swappable.
  No per-frame cost stated. [W, https://esotericsoftware.com/spine-in-depth]
- Spine meshes page: vertex positions are computed by the CPU each frame; "the number of
  vertices in a mesh should be kept to a minimum to reduce CPU usage"; each bone influence
  adds a vertex transform (a 100-vertex mesh with 2 bones per vertex needs 200 transforms);
  prefer weights over deform keys; a tight hull saves fill rate (blank pixels not drawn);
  no vertex limit given. [W, https://esotericsoftware.com/spine-meshes]
- Draw calls with Spine: community reports say meshes are the usual source of high draw
  counts; one Godot answer says Godot does not batch 2D triangle meshes (each Spine mesh
  node one draw call) and that batching matters less on modern APIs; Unity users report
  atlas page and shared material as the levers; spine-cocos2dx flushes a batch per skeleton.
  Anecdotal. [S, search summary of https://forum.godotengine.org/t/anyone-know-why-a-single-spine-model-takes-up-dozons-of-draw-calls/108149
  and Spine forum threads; not opened]
- Blightbound (G. van Dongen, Game Developer, 11 Mar 2021): sprite sheets were too large
  for high-resolution art, screen-filling bosses, high frame rates and swappable gear;
  an Awesomenauts character used up to 16 MB of texture; all Blightbound characters and
  enemies use about 65 MB over 4,600 character parts; animations exported at 30 fps and
  interpolated to 60 or 144; the team tried Spine, rejected it (could not swap a part mid
  animation) and used After Effects with Duik plus a custom exporter; in-game mesh
  deformation was not supported (deformations drawn as separate frames). [W,
  https://www.gamedeveloper.com/programming/finding-a-suitable-toolchain-for-animating-blightbound-s-2d-characters]
- Unity 2D Animation package: docs page opened covers only the PSD importer and
  compatibility table; nothing on skinning cost [W, https://docs.unity3d.com/Packages/com.unity.2d.animation@18.0/manual/index.html].
- Live2D Cubism editor manual, performance: factors named are state changes between
  consecutive ArtMeshes (texture, blend mode, clipping), count of ArtMeshes, polygons,
  deformers, deformer division, hierarchy depth, parameters per object (the largest impact;
  "typically recommended that up to two settings be used"), objects outside warp range, large
  masks; no other numbers. [W, https://docs.live2d.com/en/cubism-editor-manual/performance/]
  Cubism 5.3: offscreen drawing and advanced blends cost more draw load and memory, growing
  with display size [S, search summary of https://docs.live2d.com/en/cubism-editor-manual/cubism5-3-notes/; not opened].
- DragonBones: community reports of CPU mesh deformation in the PixiJS v8 runtime and of no
  batching in an OpenFL port; Egret reportedly abandoned it (a README author's claim).
  No official numbers. [S, search summary of https://unpkg.com/dragonbones-pixijs@1.0.5/README.md
  and https://community.openfl.org/t/gaf-dragonbones-spine-spriter-in-openfl/9709?page=2; not opened]
- Rive for characters: bones and meshes for vector and raster art, hand-drawn smear frames
  switchable over a bone rig; no frame rates or memory figures; named game example only as a
  case-study link (Pocketwatch Games), Duolingo for UI/characters. [W, https://rive.app/use-cases/character-animation]

### 2.4 Vector art in games

- Flash/Scaleform: GFx rendered Flash UIs and HUDs with a GPU vector-to-triangle tessellation
  engine, subpixel-triangle edge AA, and a mesh cache for the triangle data; Autodesk acquired
  Scaleform in March 2011; discontinued 12 July 2017 (Wikipedia; another search result said
  2018, so the date is disputed); used for UI in Borderlands, CS:GO, GTA V. [W,
  https://en.wikipedia.org/wiki/Scaleform_GFx]
- A "more than 200 triangles, probably convert to a bitmap" rule of thumb, and "large shapes
  or significant scaling consume more memory from tessellation", were reported by a search
  summary of Epic's Scaleform best practices; the page itself returned HTTP 403 / redirect,
  so the claim is unverified [S, https://docs.unrealengine.com/udk/Three/ScaleformBestPractices.html] [U].
  The Autodesk rendering FAQ confirms only that per-frame use of the Drawing API "may incur
  significant CPU overhead" and masks should stay in "single digits" [W,
  https://help.autodesk.com/cloudhelp/ENU/Scaleform-Help/scaleform_help/faqs/rendering.html].
- Adobe AIR mobile GPU rendering guidance: the GPU breaks vector graphics into triangle meshes
  and cost rises with shape complexity; morph shapes are costly since they are re-tessellated
  every frame; overlapping shapes hurt (every element drawn even if hidden). [W,
  https://help.adobe.com/en_US/as3/mobile/WS5d37564e2b3bb78e5247b9e212ea639b4d7-8000.html]
- Klei (Don't Starve): art mostly made in Flash and exported to a proprietary animation
  format; symbol-based animation, atlases (a modder found one image per 2048x2048 atlas in
  their case); the engine is custom C++. Rendering as textured quads is not stated by any
  source found. [S, search summary of https://forums.kleientertainment.com/forums/topic/118899-animation-questions-klei-devs/
  and https://gdcvault.com/play/1020165/2D-Animation-at-Klei; GDC 2017 talk summary page
  https://gamedeveloper.com/art/video-doing-2d-game-animation-the-klei-way dated 2 Jun 2017
  confirms Flash and symbol-based animation, costume swapping and reuse; not runtime rendering.]
- Unity Vector Graphics package (docs, experimental, "not recommended to be used in
  production"): SVG subset imported to sprites; paths tessellated to triangle meshes at
  import or run time (step distance, max chord deviation, max tangent angle; smaller steps
  give more triangles); explicit rasterize-to-texture (`RenderSpriteToTexture2D`) also
  available; gradients and textures use an atlas that is "expensive" to generate; clipping
  costly; no text, masking per pixel, filters. [W, https://docs.unity3d.com/Packages/com.unity.vectorgraphics@2.0/manual/index.html]
- Godot: SVGs rasterized at import by default (ThorVG; limited feature support; scale
  option); a DPITexture can be re-rasterized at run time to match the oversampling factor; a
  forum report says higher SVG scale is sharper but costs "massive" memory (user report). [W,
  https://docs.godotengine.org/en/latest/tutorials/assets_pipeline/importing_images.html;
  user report via search summary https://forum.godotengine.org/t/svg-texture-quality-issues-sharp-when-zoomed-in-blurry-when-zoomed-out/129164, not opened]
- Bevy: `bevy_vello` renders Vello scenes, text, SVG and Lottie in UI or world space;
  README warns "The support of SVG and Lottie is limited", web depends on WebGPU and is "not
  currently a primary target", says nothing on performance or mobile. [W,
  https://github.com/linebender/bevy_vello]
- Vello README (0.12.1): "alpha state"; open items include blur/filter effects, glyph caching,
  "GPU memory allocation strategy"; one benchmark: 177 fps on the paris-30k scene on an M1 Max
  at 1600 px square, called a best case; needs compute shaders. [W, https://docs.rs/crate/vello/0.12.1]
  No source found for Vello in a shipped game.
- Lyon: path tessellation to triangles for GPU 2D rendering, no built-in antialiasing (use
  MSAA, TAA or FXAA), no benchmarks in the README; intended to be useful in games. [W,
  https://github.com/nical/lyon] `bevy_prototype_lyon` was not found/opened.
- Rive in games (Unity runtime): one Rive Panel renders into one Render Texture and widgets under
  it share that texture; prefer few panels on mobile; single `.riv` keeps all contents in memory;
  background-thread mode if Rive work shows in frame time; swap to lower resolution assets on
  low-memory devices; no numeric thresholds. Rive's pitch is UI and animations (resolution
  independence, small files), not platformer worlds. [W, https://rive.app/docs/game-runtimes/unity/best-practices;
  https://rive.app/game-ui via search summary]
  Published frame numbers for Rive in games: none found (also `research/rive-renderer.md` line 157).
- Rive's own claim of 120 fps animation is qualitative [R, `research/rive-renderer.md` line 152].

### 2.5 Named cartoon-style platformers (art build and rendering, with sources)

- Cuphead: all animated art drawn, penciled and inked on paper, coloured in Photoshop,
  animated "on the ones" (24 fps animation, game at 60 fps), about 50,000 frames per Unity's
  case study; Unity features named: Sprite Renderer, Sprite Packer, 2D Physics, particle effects.
  [W, https://unity.com/made-with-unity/cuphead] (no date; vendor marketing page). Game Developer,
  A. McAloon, 29 Jun 2017: a small enemy "over 100 frames of hand-drawn animation", a new attack
  30+ frames; nothing on memory or resolution. [W, https://gamedeveloper.com/design/the-unique-development-constraints-of-i-cuphead-i-s-painstakingly-hand-drawn-art]
- Hollow Knight: hand-drawn art, animation frames hand-drawn in Photoshop saved as PNGs, per
  Unity case study [S, search summary of https://unity.com/case-study/hollow-knight; not opened];
  Game Informer, 15 Oct 2018: sketches photographed with a phone, cleaned up and put into the
  engine; no rendering, layer or parallax detail. [W, https://www.gameinformer.com/2018/10/16/the-making-of-hollow-knight]
- Ori and the Blind Forest: MCV, 1 Dec 2014: artists built, previewed and animated in the Unity
  editor; "Full HD 2.5D"; gigabytes of hand-painted and animated art; "insane levels of
  parallaxing" at steady 60 fps; custom "Ubershader" framework for lighting and environment
  animation; GPU-simulated water and motion blur. [W, https://www.mcvuk.com/development-news/unity-focus-making-ori-and-the-blind-forest/]
  Character animation was rendered from a 3D rig into sprites (see 2.2, third-party GDC notes).
- Rayman Origins and Legends (UbiArt Framework): described as an engine organizing 2D animated
  vector graphics into a game, optimized for HD, 60 fps above 1080p [W,
  https://en.wikipedia.org/wiki/UbiArt_Framework, which says "technical details are sparse"];
  skeleton and bones applied to individual assets with the tool handling deformation (quote
  attributed to a Ubisoft blog) [S, search summary of https://giantbomb.com/wiki/Concepts/Ubiart_Framework,
  page returned 403]; a hybrid of hand-drawn keyframes and bone animation named GenAnim [S,
  search summary of https://www.gamebusiness.jp/article/2014/03/21/9382.html, not opened]. GDC
  2013 talk by A. Dusautois and C. Villez; page dated 3 Aug 2018, no technical content [W,
  https://gamedeveloper.com/design/video-how-ubisoft-reinvented-i-rayman-i-]. Whether the
  source art is vector at run time or rasterized from scans: not established ("scanned" levels,
  from a search summary of an MCV article, unverified).
- Don't Starve: see 2.4.
- Cat/other examples skipped: no source obtained.

### 2.6 What parallax costs

- Sprite engine: Godot Parallax2D scales layer movement by `scroll_scale` per axis (example
  layers from 0.7 down to 0.1), repeats by adding one copy of the layer's children offset by
  `repeat_size`; zooming out needs extra copies (`repeat_times`); no performance figures.
  [W, https://docs.godotengine.org/en/stable/tutorials/2d/2d_parallax.html]
- Measured anecdote: a Godot user (5 Jun 2016, Intel HD 4000, 1600x900) saw removing about 8
  parallax layers save 8.3 ms (45-55 fps to 180-220 fps); replies attribute the cost to pixels
  drawn and overdraw, suggest trimming transparent areas and shapes covering only non-empty
  pixels; another user (2018) reported 8 to 14 fps gains from splitting large textures and
  hiding off-screen pieces with 7 layers. [W, https://forum.godotengine.org/t/2d-graphics-how-to-get-decent-performance/34025]
- Android overdraw docs: overdraw is drawing a pixel more than once in a frame; transparency is
  the key contributor; fill rate may be low on less capable GPUs [S, search summary of
  https://developer.android.com/topic/performance/rendering/overdraw; not opened]. Unity forum
  thread on full-screen scrolling layers (overdraw adds up) [S, https://discussions.unity.com/t/avoid-overdraw-on-advanced-parallax-scrolling/563757; not opened].
- Subpixel layer speeds: Godot forum thread, 2 Jun 2025 (320x180 viewport, parallax makes
  jitter more visible): positions snapping to the pixel grid produce stepped motion; "jitter
  is fundamental to fully pixel perfect display"; suggestions: scale pixel art up so subpixel
  positions exist, or accept jitter. [W, https://forum.godotengine.org/t/smooth-camera-in-pixel-perfect-game/112586]
  Unity Pixel Perfect Camera snaps sprites to the pixel grid without changing transforms [S,
  search summary of https://docs.unity3d.com/Packages/com.unity.render-pipelines.universal@15.0/manual/2d-pixelperfect.html].
  These concern pixel art on a low-res target; behaviour of HD hand-drawn layers at fractional
  speeds on an HD target: no source found.
- Vector renderer parallax: Spinext numbers in 1.1 and 1.6 (offsets only if whole-pixel);
  no outside source on parallax in vector renderers found.

### 2.7 Camera zoom, rotation, squash and stretch, particles, lighting

- Camera zoom: Godot Camera2D zoom handled in Parallax2D (repeat copies fill gaps) [W, Godot
  parallax page above]; Unity guide recommends temporary cutscene zooms as exceptions to a
  single PPU/camera size [W, Unity blog 2018 above]. How common zoom or rotation is in
  platformers: no sourced statistic found.
- Squash and stretch: Spine meshes and FFD support it [W, Spine in depth]; Ori's 3D-rig sprite
  pipeline allowed non-uniform bone scaling, body squash to about 10 px on landing, tail to
  about 3x length [W, third-party GDC notes, 2.2].
- Particles: Cuphead used Unity particle effects [W, Unity case study]. Others: none sourced.
- Lighting and shaders: Unity URP 2D: 2D lights, normal and mask maps, 2D shadows, with a
  light-batching debugger to use fewer textures; no costs given [W, https://docs.unity.com/en-us/engine/6000.0/manual/unity2d/2d-urp/2d-index].
  Ori's Ubershader (2.5) and hand-lit assets in the first game [S, search summary of an
  interview; unverified].
- Per-pixel effects inside the Spinext spec: none (SPEC supports colour, opacity, groups,
  clips only; section 1.4).

## Not found / uncertain

- Shipped-platformer numbers: typical sprite counts, draw calls, atlas memory at 1080p/4K,
  frame times at 120 Hz. Only the Unity tilemap page's example (13 ms on iPhone 7), the
  Godot parallax anecdote and Blightbound's 65 MB figure were found.
- Per-frame cost of skeletal mesh deformation (Spine, Unity 2D Animation, DragonBones,
  Live2D): none published; Spine only says CPU cost scales with vertices and weights.
- Any published frame time for Rive's renderer, bevy_vello, Vello, Lyon in a game; any shipped
  platformer rendering vector paths analytically each frame; mobile results for Vello.
  Scaleform 200-triangle rule unverified at its source page.
- How UbiArt, Klei, Hollow Knight, Cuphead (atlas sizes, memory, whether vector at run time)
  actually render; GDC talk contents (video only).
- Whether Hollow Knight/Cuphead use parallax layers as large textures and their memory.
- Spinext: Line and Paragraph element counts; raster and tile counts per scene in one table;
  any measurement shaped like a game (many small moving rasters, per-layer fractional
  offsets, animated skeletons as many fills re-rasterized per frame); any 120 Hz frame data;
  paced (16.7 ms) numbers for Tiger/Paris move frames; whether "deep" blocks mean fewer fills
  in view (inferred).
- The differing wording between the non-goal "arbitrary clip paths" (design/003) and SPEC
  R13's raster-shaped group clips.
- Tile size 16x16 is from the task brief and one findings line, not a SPEC section I read.
