# Effects taxonomy notes: follow-up 3, removed caches

Round 2 notes for [the charter](../effects-taxonomy.md), Assignment 3 of
[the gap pass](gap-pass.md): caches that were added and later removed,
restricted or declined, and why. Gathered 2026-12-22.

**How to read the evidence.** "Stated" is what an author wrote in a
commit message, code review, pull request or changelog. "Inferred" is a
conclusion from a diff or the source. The two are never mixed in a cell.

**How pages were read.** All raw (HTML stripped to text, plain source
files, or the GitHub REST API without an account); none through a
summarizing fetch. Search-engine summaries were used only to find
addresses. `SKIA` and `FLUTTER` are the checkouts named in
[README.md](README.md). `V#N` = github.com/linebender/vello/pull/N (or
/issues/N); `CR N` = codereview.chromium.org/N (Skia's reviews before
Gerrit); `SKC <sha>` = skia.googlesource.com/skia/+/<sha>; `AOSP <sha>`
= android.googlesource.com/platform/frameworks/base/+/<sha>.

## Summary

| Cache | Added | Removed or restricted | Stated reason | Replaced by |
|---|---|---|---|---|
| Vello `Recording` / `CachedStrips` | 2025-08-13, V#1137 | Glyph caching in it 2026-04-14, V#1562; all of it 2026-05-04, V#1611 | Unused, and in the way of other features; removed "for now". Not a performance failure: the authors call the data promising | Nothing equivalent. Glyph atlas (experimental) covers text only |
| Skia Ganesh layer hoisting: the **cache** | 2014-04-03 | Reuse switched off 2014-10-29 (CR 678403002) | That change: to prevent ghosting on tiled architectures | Hoisting without reuse |
| Skia Ganesh layer hoisting: the **pass reordering** | 2014 | Disabled 2016-05-04, deleted 2016-07-13 (CR 1945413003, CR 1950523002) | **None stated.** Reviewers mention a planned replacement and an unnoticed disable | Render task reordering (inferred) |
| Skia GPU image-filter results across frames | **Never shipped** | Dropped during review, 2014-07-24 (CR 414483003) | Consensus not to keep texture-backed results between frames; to be revisited after a resource-cache cleanup | 32 MB cache per filter evaluation |
| Android HWUI path, tessellation, gradient and other caches | 2010 (paths), 2014 (tessellation) | Unused by default from 2017-09; deleted 2018-05-03 (AOSP 8cafcc628fc2) | Only that they were dead | Skia's own caches, with the Skia pipeline |
| Flutter raster cache under Impeller | Never enabled there | 2022-03-23, engine PR 32213 | **None stated** in the change; reasons appear in 2023 (known, `impeller-design.md`) | Nothing |
| Android `RenderEffect` result cache (restricted) | before 2021-09 | Made conditional 2021-09-22, AOSP 4a6b60a5a843 | Fence waits that never signal on some GL drivers | Uncached path when the property is off |

**What the set shows (inference).** In no case did an author say that a
retained result cost more than it saved. The two best documented
retirements (Vello, Skia's cached layers) were about upkeep, correctness
and who would use it. "These precedents show that retention does not pay"
is therefore not supported by the record. Nor is the opposite: where a
gain was measured, it was on static content.

## 1. Vello: strip-caching recordings

| Question | Answer | Source |
|---|---|---|
| What it kept | A command list plus `CachedStrips`: the strips, the alpha (coverage) bytes, and each geometry command's start index. CPU side, owned by the caller | V#1137 description; `sparse_strips/vello_common/src/recording.rs` at the parent of 39ec863 |
| Key | None. The caller held the `Recording` and decided whether it was still valid. The example compared the current transform with the recorded one: identical, pure translation, or neither | V#1137 description |
| On replay | Cached strips re-used; alpha indices patched, and the alphas appended to the scene's buffer (so replay still copies, proportional to strips and alphas) | V#1137 description and review |
| Added | Proposed 2025-07-30, merged 2025-08-13 (A. Gemberg, `grebmeg`); glyph runs added by V#1153 | V#1137, V#1153 |
| Glyph caching dropped | V#1562, merged 2026-04-14: glyph commands still recorded, but no longer cached | V#1562 description |
| Removed | V#1611, opened 2026-04-29, merged 2026-05-04 as 39ec863 (L. Stampfl); released in 0.0.8, 2026-05-15 | V#1611; `vello_cpu/CHANGELOG.md` on `main` |

**Stated reasons**
- The approving review of V#1611 (`grebmeg`, 2026-05-04, who wrote the
  feature) is the fullest public statement. Three points: it was unused; it
  "has been getting in the way of developing other features"; and the
  original aim, applying transforms to strips, had promising data. The
  decision was to remove it for now and revisit when the timing is better.
- The changelogs say only that the implementation had a number of
  downsides, without listing them.
- V#1562 (Stampfl, 2026-04-07) gives the concrete burden. `Recording` lived
  in the shared crate and had to replay glyphs, so text types and a second
  copy of the glyph-run builder had to live there too, against the plan to
  isolate text in its own crate. Recording COLR and bitmap glyphs panicked.
  In a comment there (2026-04-13) he says glyph recording was not needed,
  and that removing it allowed many simplifications.

**Difficulties on the way (stated in each PR)**

| Issue | Source |
|---|---|
| Cloning the whole alpha buffer for each new recording was called very problematic in review; fixed before merge | V#1137 review, 2025-08-06 |
| Replay leaves the renderer's transform, paint and stroke state changed | V#1137 review; doc comment in `recording.rs` |
| Multithreaded CPU rendering unsupported at first; then all recording ran on the main thread, so recordings gained nothing from threads | V#1190, merged 2025-09-09 |
| Strip and alpha storage had to be split from the strip generator | V#1208, merged 2025-09-15 |
| Transform not captured, so glyphs were built at identity | V#1217, merged 2025-09-16 |
| Crash on replay of commands wholly off screen | V#1222, merged 2025-09-16 |

**Measurements the authors gave.** Ghostscript Tiger, `vello_hybrid`
example, release build, 6,850 strips and 308,048 alpha bytes; machine not
named; single runs read from screenshots, so indicative only. The PR calls
them rough. Its screenshots do not say what the timer covers.

| Case | Time | Source |
|---|---|---|
| Fresh | 13.76 ms | V#1137 |
| Identical transform | 0.10 ms | V#1137 |
| Translated (experimental, never merged) | 0.16 to 0.52 ms | V#1137 |
| Tiger again: fresh, then identical | 14.69 ms, then 0.10 to 0.36 ms | V#1153 |
| "Hello, Vello!": fresh, then identical | 0.474 ms, then 0.003 to 0.010 ms | V#1153 |

**Answers to the brief**
- *Memory, invalidation, API burden, or too little gain?* Stated: no user,
  and engineering burden. Gain was not disputed. Neither memory nor
  invalidation is given as a reason in anything public that was read.
- *Did replay under integer translation land?* No. V#1137 defers it, citing
  a vertical misalignment (strips sit on a tile grid; that explanation is
  inferred) and a panic when a translation makes the unsigned 16-bit strip
  coordinates negative. `recording.rs`, both at tag `sparse-strips-v0.0.7`
  and at the parent of the removing commit, has no translation code. The
  feature was therefore removed without ever having its intended use
  (inference).
- *Is a replacement planned?* Only "revisit". Issue V#1491 (Blitz, opened
  2026-03-05, still open) asks to render a scene into a texture or atlas
  slot retained between frames; the item is unchecked and has no reply. R. Levien, on
  V#1380 (2026-02-05), named capturing and playing back scene recordings as
  a next step; the removal came three months later.
- *A false friend.* The `CommandRecorder` / `record.rs` of the later
  rewrites (V#1701, merged 2026-06-18; V#1759) is a per-frame command
  buffer, not a cache.

**Not read.** V#1611 points to a Zulip topic, "Removing recordings from
vello_common" (xi.zulipchat.com, channel `vello`). That address serves a
script-only application, with no static archive found, so it was left
alone. The "downsides" may be itemised there.

## 2. Skia Ganesh: layer hoisting

Two ideas that are easily conflated: **hoisting** (render `saveLayer`
contents before the main pass, so as to switch render targets less) and
**caching** (keep those layers for the next draw or frame). The caching
went first, about eighteen months before hoisting was disabled.

| Date | Change | Source |
|---|---|---|
| 2014-04-03 | `GrLayerCache` added, to cache pre-rendered saveLayers | SKC e930a075625d; CR 217343006 |
| 2014-07-31 | CTM added to the key, so layers re-render when it changes | CR 433553002 |
| 2014-08-18 | Benchmarks published with caching **off** (below) | CR 476833004 |
| 2014-09-29 | Key cut to the CTM's upper 2x2, so a moved layer can be found again | CR 609403003 |
| 2014-10-20 | Clip added to the key and the **entire** CTM restored. Stated: "to focus more on hoisting rather then caching" [sic] | CR 640773004 |
| 2014-10-29 | Atlas discarded after every multi-picture draw. Stated: to prevent ghosting on tiled architectures. The same change introduces `GR_CACHE_HOISTED_LAYERS`, set to 0 | CR 678403002; `src/gpu/GrLayerCache.h` at 4ab5a9048cf3 |
| 2014-11-03 | Hoisting always on inside Skia, to stop the code rotting and prepare for Chromium | CR 698493002 |
| 2014-12-01 | Key changed again: adding the canvas CTM had raised the miss rate through accumulated floating-point error | CR 753253002 |
| 2014-12-23, 2015-01-06 | Enabled in Chromium, then disabled as too late in the release cycle | CR 796933006, CR 835343002 |
| 2016-05-04 | Disabled in Skia, in a form easy to revert | CR 1945413003; SKC 325474dd42db |
| 2016-07-13 | Deleted (31 files; about 3,000 lines net) | CR 1950523002; SKC dda54455a20d |

- **Key at the end:** picture ID, the initial canvas matrix, and the chain
  of operation indices leading to the `saveLayer`
  (`src/gpu/GrLayerCache.h` at 325474dd42db, `GrCachedLayer::Key`).
- **Was reuse on before 2014-10-29?** Inferred: yes. The older code tested
  a macro, `DISABLE_CACHING`, that neither `GrLayerCache` file defines; a
  build flag cannot be excluded. The new macro was still 0 when hoisting
  was disabled in 2016, so what was deleted did not reuse layers across
  draws unless someone edited the source.

**Stated reason for the final removal: none.** What the reviews do say:
- R. Phillips worried that disabling it "might cause a perf regression on
  tiled architectures" (SKC 325474dd42db); hence two steps.
- B. Salomon (2016-06-27, CR 1950523002) thought they might be holding off
  until the hoister's replacement was complete, but was not sure.
- Phillips (2016-07-13, same review) proceeded because the disable seemed
  to have landed without notice; that is, no regression was reported.

**Measurement** (CR 476833004; Windows, 200 repeats, caching off; framebuffer
binds in brackets; the first figure of each pair is without hoisting):

| Page | Simple | Tiled |
|---|---|---|
| boogie | 5.62 ms (811), 5.77 ms (409) | 7.72 ms (811), 7.49 ms (809) |
| carsvg | 60.37 ms (141,990), 42.82 ms (72,279) | 115.13 ms (256,929), 84.71 ms (165,630) |

With caching off, any gain comes from fewer target switches: clear on
carsvg, none on boogie. No measurement of the *caching* was found. These
are desktop figures.

**Replacement (inferred).** Ganesh now reorders render tasks for the same
purpose: `GrContextOptions::fReduceOpsTaskSplitting`, on by default, says
offscreen draws are done up front rather than interrupting the main pass
(`SKIA/include/gpu/ganesh/GrContextOptions.h:156-162`;
`SKIA/src/gpu/ganesh/GrRenderTaskCluster.h:16-28`, copyright 2021). No text
was found that names it as the successor. It reuses no content across
frames.

## 3. Skia: GPU image-filter result cache

**This corrects the round 1 note.** `skia-layers.md` says GPU results
"moved from the global cache to a per-evaluation transient cache". The
review shows that the GPU path never had the cross-frame cache.

| Step | Fact | Source |
|---|---|---|
| Proposal, 2014-07-22 | S. White proposes a persistent result cache, 128 MB for CPU and 32 MB for GPU, aimed at frame-to-frame coherence | CR 414483003, message 1 |
| Decision, 2014-07-24 | After an offline talk with B. Salomon, the consensus is "not to persist texture-backed SkBitmaps between frames". The GPU gets a cache freed after each traversal; White accepts lower GPU performance for now | same, message 7 |
| Landed, 2014-08 | Persistent on CPU, transient on GPU. Key: filter unique ID, CTM, clip bounds, source generation ID | same; SKC 55b6d8be997a |
| Named, 2016-09 | `kDefaultTransientSize` (32 MB) named, to tell it from the persistent size | CR 2360663002 |
| Now | Ganesh and Graphite each create one per evaluation | `SKIA/src/gpu/ganesh/image/GrImageUtils.cpp:749`; `SKIA/src/gpu/graphite/TextureUtils.cpp:748`; `SKIA/src/core/SkImageFilterCache.h:60` |

- **Reason, as far as stated:** the consensus itself, plus a plan to
  revisit the GPU path when the GPU resource-cache redesign was done. The
  argument behind it was offline and is not recorded. GPU memory pressure
  is a likely motive (inference).
- **Was it revisited?** The current code says not. No later change
  attempting it was found, but Skia's review site disallows automated
  reading, so later reviews were not searched.
- **Measurements.** Persistent, across frames: about 4x on an SVG filter
  page, on a Z620 and a Nexus 10 (CR 414483003); the backend is not named.
  Transient, within one evaluation: about 23 ms to 6 ms in a benchmark of a
  filter graph with shared inputs (CR 2360663002).
- **The CPU cache was itself in question.** In 2015 Skia tried to move it
  into the general resource cache, because its size and non-discardable
  memory were seen as a problem (CR 1370323002, M. Reed, 2015-10-13). Peak
  memory in the test tool fell by about 113 MB. The trial landed only
  briefly.
- **A lesson on keys.** White notes in CR 414483003 that caching worked
  only because the IDs of unchanged filters survived from one recorded
  picture to the next, although Blink rebuilt the subtrees that had changed.
  Identity across re-recording was the hard part, not storage.

## 4. Android HWUI: path, tessellation and other caches

| Date | Change | Source |
|---|---|---|
| 2010-08-04 | `PathCache.cpp` first appears, with path support (R. Guy) | GitHub mirror history of `libs/hwui/PathCache.cpp`, commit 7fbcc0492fca |
| 2014-06-02 | `TessellationCache` added: shadow and round-rect tessellation on worker threads, cached where possible (C. Craik) | AOSP 05f3d6e5111f |
| 2016-07-07 | Runtime switch between HWUI's own GL renderer and Skia's GL or Vulkan pipelines | AOSP 03de074d0510 |
| 2017-07 to 2017-09-05 | Default switched to Skia's GL pipeline, after earlier attempts. The August attempt says many correctness and performance concerns had been addressed | AOSP 4bc27b6e64dc, AOSP 04f1f011397e |
| 2018-04-09 to 04-12 | HWUI's own GL pipeline removed, in a numbered series (J. Reck) | AOSP 18f442eb2d9c, 44627c264f24, 1072fffddbd0 |
| **2018-05-03** | **Caches deleted** (Mike Reed): Fbo, Gradient, Patch, Path, Program, RenderBuffer, Tessellation and Texture caches | AOSP 8cafcc628fc2 |
| 2018-05-03 | `FrameBuilder` and the duplicate display list deleted | AOSP d9d7f127b5f0 |

- **Stated reason:** the title, "remove (dead) caches from hwui", and
  nothing more. They were dead because the renderer that used them had gone.
- **Inferred:** they fell with their renderer; no one judged the caches
  themselves. Nothing read says why the renderer was replaced.
- **Keys:** `PathCache` held alpha textures in a least-recently-used cache
  bounded by bytes, keyed by shape type, dimensions or path generation ID,
  paint style, join, cap, miter, stroke width and path effect (`PathCache.h`,
  `pie-release`). `TessellationCache`: see `android.md`.
- **Release boundary:** the headers are in `pie-release` and absent from
  `android10-release` (checked for four of them on the GitHub mirror).
- **Measurements:** none given.
- **Earlier removal:** `LayerCache` was deleted on 2016-07-07 with the
  first-generation renderer (AOSP 5e00c7ce0631; the message gives only a
  bug number).

**`RenderEffect` results** (restricted, not removed). AOSP 4a6b60a5a843
(N. Jawad, 2021-09-22) made the caching conditional: some GL drivers wait on
a fence that is never signalled, causing ANRs system-wide. The stated
problem is a GL driver fault, not the cost of caching. It says nothing
about Vulkan.

## 5. Flutter: raster cache under Impeller

- **The originating change:** engine PR 32213, C. Garde, merged 2022-03-23
  as bc30c91d8f07. It adds `Surface::EnableRasterCache()` (default true),
  overrides it to false in the Metal Impeller surface, and has the
  rasterizer pass the negated value as "ignore raster cache". This was eight
  days after the switch that selects Impeller (engine PR 31959, 2022-03-15).
- **Stated reason: none.** The description is empty; the only review remark
  asks for a test.
- **Inferred:** Impeller never used the raster cache in a shipping engine, so
  it was *declined at birth*, not removed on evidence from Impeller. The
  reasons in issue 131206 (2023; see `impeller-design.md`) were written
  sixteen months later, and rest on experiments with the Skia backend.
- **Still so:** `FLUTTER/engine/src/flutter/flow/surface.cc:25-27`, and the
  Impeller overrides listed in `flutter-framework.md`.

## Retention

What this adds to the standing question, for a renderer that keeps
rasterized coverage (all inference, from the sections above):

1. **Translation is the use that matters, and nobody shipped it.** Vello
   aimed at it and stopped at alignment and negative coordinates. Skia
   removed the offset from its layer key, then put the full matrix back
   three weeks later. HWUI's round-rect tessellations did key on shape,
   without position (`android.md`).
2. **Matrices as keys leak.** Skia's miss rate rose from accumulated
   floating-point error until the key became structural.
3. **Identity must survive re-recording.** Skia's filter cache depended on
   it; Vello left it wholly to the caller, and had no caller.
4. **A command-level cache spreads through the API.** Vello's had to
   understand every drawing command, glyphs included, and threading. That
   was its stated burden.
5. **Separate the gain of reordering from the gain of reuse.** Skia's
   published hoisting numbers contain no reuse at all.
6. **Tilers.** The one stated objection to keeping an atlas across draws was
   ghosting on tiled GPUs. The mechanism is not described; loading old atlas
   contents into tile memory is a plausible reading (inference).

## Looked for and not found

- The contents of the Vello Zulip topic (needs a script-running browser).
- Any mention of the removal on the Linebender blog. August 2025 announces
  the caching (linebender.org/blog/tmil-20/); the last monthly post, 2026 Q1,
  predates the removal.
- Any reason, in public, for deleting Skia's layer hoister.
- Any measurement of cached (rather than merely hoisted) layers.
- The argument behind not persisting GPU filter results.
- Why HWUI's own renderer was replaced: no commit, talk or post found.
- Whether Chromium enabled hoisting again between January 2015 and May 2016.
  The removal reviews imply its recorder still gathered the layer data (CR
  2149533003), not that hoisting was on.
- **Access limits.** skia-review.googlesource.com, android-review and
  cs.android.com disallow automated reading and were not read.
  googlesource `+log` pages are disallowed too: two were requested before the
  robots file had been checked, returned 403, and were not retried. File
  histories came from the GitHub API instead.

## Contradictions between sources

- `skia-layers.md` (retention section) says GPU filter results moved from a
  global cache to a transient one. CR 414483003 shows that the GPU path was
  transient from the start. The gap pass's phrase "now a new transient cache
  an evaluation" carries the same slip.
- `skia-layers.md` dates layer hoisting's end to about 2016, from memory.
  Confirmed: 2016-07-13. But its cache had been off since 2014-10-29.
- Vello's changelog (downsides of the implementation) and the V#1611 review
  (unused, in the way, promising data) differ in emphasis, not in fact.
- `android.md` lists `TextDropShadowCache` among the old caches. The
  deleting commit 8cafcc628fc2 does not list that file; where it went was
  not traced.

## Leads for other areas

- Verifier: the V#1611 review, CR 414483003 message 7, and CR 678403002 are
  the load-bearing sources here.
- Someone with a Zulip session could read the topic linked from V#1611 in a
  few minutes; it is the one source likely to add reasons.
- Vello's remaining cross-frame coverage cache is the glyph atlas: V#1458
  (2026-02) and the open V#2156 (2026-12).
