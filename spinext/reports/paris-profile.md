# Where the CPU time of a Paris frame goes (step dm4)

Design: [design/013](../../design/013-spinext-demo.md), step dm4;
blocks as [design/009](../../design/009-spinext-timing-harness.md)
defines them. Findings only: nothing was tuned or fixed. Figures are
**[M]** (measured here, with the run named) or **[I]** (inferred:
arithmetic on measured figures, or read from the code). Every figure
here is **one run, informal**: design/009 reports a figure only as a
median over runs, which this is not.

## What was run

- **The `bench` blocks** (new in dm4): `spinext-timing run --out
  target/timing-data/dm4-first --blocks bench`, once. Each block
  renders, through the demo's guarded frame builder (`Stage::build`:
  culling and clipping against G, preparing the fills its rasters lack,
  `rasterize_all`), `render_in_place` of the whole surface, `wait()`,
  then the release of the stale rasters; its view alternates between
  two views, so every timed frame is one view change of the kind named:
  `move` (±3 px in x), `zoom` (home and 1.01 times home about the
  centre), `rotate` (0 and 1°), `fracpan` (±0.5 px), and for Paris
  `deep-move` and `deep-zoom` (the same at 1,000 times home). `metal`
  in place, T16, back to back, warm; 31 samples a block; each kind with
  and without stage markers. Rows: `frame_wall`, `frame_cpu` (the
  measuring thread's CPU time), `gpu_cb` (with markers; `gpu_cb_plain`
  without), `prepare_wall` (the build and the release: preparing,
  clipping, queueing, releasing; not the render call or the wait).
  Before timing each block's frames (views A, B, A) were equal byte for
  byte to `cpu`'s (Tiger) or `simd`'s (Paris; `cpu` takes about 10 s a
  Paris frame, `simd` equals `cpu` by R46 and its own suites). The
  1-minute load average at the start was 2.42 [M].
- **The profiles**: Paris, 1280 × 800, `move`, `zoom` and `deep-move`
  (deep-move's CPU time was high for 31 fills in view), each with
  `--blocks bench:paris-1280x800 --bench-only KIND --samples N` (N =
  1,000, 400, 4,000), the diagnosis aid dm4 adds to loop one block
  without markers for as long as a sampler needs; 25 s after the start
  (load, references, checks done), `/usr/bin/sample <pid> 10 1` (10 s,
  1 ms), as [flattener-profile.md](flattener-profile.md) did. Samples
  of the measuring thread only (about 7,460 each), attributed to the
  nearest enclosing function of a category; the raw output stays on the
  machine. Each profile run's own medians are given beside it.

## The first run's table

Medians of the block without markers, ms (31 samples, one run) [M,
dm4-first]. Items are the steady alternation's two frames (B after A, A
after B) where they differ.

| Block | frame_wall | frame_cpu | gpu_cb | prepare_wall | fills in view | fills prepared | clipped | segments prepared | candidates |
|---|---|---|---|---|---|---|---|---|---|
| tiger 1280×800 move | 0.91 | 0.13 | 0.54 | 0.09 | 182 | 0 | 0 | 0 | 23,254; 23,372 |
| tiger 1280×800 zoom | 3.09 | 1.46 | 1.36 | 1.33 | 182 | 182 | 0 | 46,932; 46,670 | 23,748; 23,372 |
| tiger 1280×800 rotate | 3.07 | 1.39 | 1.36 | 1.27 | 182 | 182 | 0 | 46,667; 46,670 | 23,281; 23,372 |
| tiger 1280×800 fracpan | 2.99 | 1.34 | 1.38 | 1.23 | 182 | 182 | 0 | 46,670 | 23,318; 23,372 |
| tiger 2048² move | 2.18 | 0.19 | 1.73 | 0.09 | 182 | 0 | 0 | 0 | 140,403; 140,070 |
| tiger 2048² zoom | 5.82 | 1.97 | 3.40 | 1.75 | 182 | 182 | 0 | 73,554; 73,164 | 142,943; 140,070 |
| tiger 2048² rotate | 5.65 | 1.93 | 3.34 | 1.73 | 182 | 182 | 0 | 73,149; 73,164 | 138,729; 140,070 |
| tiger 2048² fracpan | 5.79 | 1.87 | 3.39 | 1.67 | 182 | 182 | 0 | 73,164 | 140,027; 140,070 |
| paris 1280×800 move | 50.77 | 43.56 | 6.52 | 41.77 | 50,620 | 0 | 0 | 0 | 183,930; 183,806 |
| paris 1280×800 zoom | 135.58 | 116.18 | 18.64 | 110.45 | 50,620 | 50,620 | 0 | 1,096,914; 1,096,346 | 185,739; 183,806 |
| paris 1280×800 rotate | 133.87 | 116.34 | 17.25 | 110.56 | 50,620 | 50,620 | 0 | 1,096,346 | 184,748; 183,806 |
| paris 1280×800 fracpan | 127.12 | 109.53 | 17.54 | 104.23 | 50,620 | 50,620 | 0 | 1,096,346 | 183,712; 183,806 |
| paris 1280×800 deep-move | 10.92 | 8.68 | 1.74 | 8.59 | 31 | 0 | 28 | 0 | 55,050 |
| paris 1280×800 deep-zoom | 29.02 | 24.59 | 3.91 | 24.45 | 31 | 31 | 29; 28 | 1,209; 1,774 | 55,100; 55,050 |
| paris 2048² move | 57.13 | 44.24 | 11.65 | 42.39 | 50,620 | 0 | 0 | 0 | 637,295; 636,864 |
| paris 2048² zoom | 145.31 | 120.25 | 24.35 | 114.27 | 50,620 | 50,620 | 0 | 1,226,877; 1,224,006 | 640,656; 636,864 |
| paris 2048² rotate | 147.52 | 121.54 | 25.16 | 115.85 | 50,620 | 50,620 | 0 | 1,224,021; 1,224,006 | 639,211; 636,864 |
| paris 2048² fracpan | 137.84 | 112.24 | 24.37 | 106.40 | 50,620 | 50,620 | 0 | 1,224,006 | 637,041; 636,864 |
| paris 2048² deep-move | 13.06 | 9.59 | 2.94 | 9.44 | 31 | 0 | 30 | 0 | 229,376 |
| paris 2048² deep-zoom | 32.24 | 25.02 | 6.86 | 24.80 | 31 | 31 | 30 | 756; 758 | 229,376 |

No fill was culled in any block; at 2048² deep, one kept segment a
frame was shortened (Q8). The blocks with markers agree with these
within a few percent (their `gpu_cb` 0.1 to 0.2 ms above
`gpu_cb_plain` on Tiger) [M]. Every block ran on P cores throughout
(`p_share` 1.0000) [M].

**The headline:** a Paris move frame, which prepares nothing, costs
about 44 ms of CPU, 42 ms of it in the frame builder, against 6.5 ms of
GPU [M]. design/013 estimated a transform change at about 20 ms of CPU
[I there]; it is 110 to 122 ms [M].

## Where the measuring thread's time goes

Share of the measuring thread's samples [M, sample per kind]; the
milliseconds are the share times that profile run's `frame_wall`
median [I].

| Category | move (52.0 ms) | zoom (136.8 ms) | deep-move (11.2 ms) |
|---|---|---|---|
| view to fills: hash maps (`HashMap<Key, _>`, `HashMap<FillId, _>`, SipHash) | 65.2% (33.9 ms) | 28.5% (39.0 ms) | 4.5% (0.5 ms) |
| view to fills: the rest of the build's per-instance pass (placement, culling test, `BTreeMap` lookups, all inlined) | 15.2% (7.9 ms) | 15.1% (20.7 ms) | 44.3% (4.9 ms) |
| view to fills: allocation and copying (mostly `format!`) | 1.9% | 2.7% | 31.6% (3.5 ms) |
| `prepare` and the clipper | 0 | 21.1% (28.9 ms) | 0 |
| `rasterize_all` and its walks | 0 | 10.7% (14.6 ms) | 0 |
| release | 0 | 1.3% (1.8 ms) | 0 |
| frame validation | 0.4% | 1.8% | 0 |
| frame tables | 1.1% | 0.4% | 0.1% |
| place items | 1.1% | 0.6% | 0.2% |
| encoding | 0.2% | 0.5% | 0.4% |
| render call, other | 0.3% | 2.6% | 0 |
| waiting for the GPU (`InPlace::wait`) | 13.8% (7.2 ms) | 13.6% (18.6 ms) | 18.4% (2.1 ms) |
| rest | 0.6% | 1.0% | 0.4% |

Profile runs' medians [M]: move `frame_wall` 52.04, `frame_cpu` 44.34,
`gpu_cb_plain` 6.53, `prepare_wall` 43.28 ms; zoom 136.84, 117.85,
17.69, 112.80; deep-move 11.17, 8.86, 1.75, 8.89.

Top functions by own samples [M]:

- **move:** `core::hash::sip::Hasher<Sip13Rounds>::write` 31.6%;
  `hashbrown` `HashMap<frame::Key, usize>` 12.8% and 5.2%;
  `demo::frame::build`'s placing closure 10.0%;
  `RandomState::hash_one` 8.4%. Inclusive: `Stage::build` 82.3%, its
  placing closure 50.4%, `hash_one` 39.8%, the `Instance` list's
  collection (whose per-instance raster lookup hashes again) 8.4%,
  `render_in_place` 3.2%.
- **zoom:** SipHash `write` 14.5%; `spinext_core::prepare` 7.9% own
  (20.9% inclusive); `push_segment_items` 5.7%; the placing closure
  5.2%; `clip::transformed_box` 3.9% (every fill's box made again for
  the new L); `hash_one` 3.7%; the allocator about 5%;
  `walk_open_and_items` 2.7%; `queue_fill` 2.3%.
- **deep-move:** the placing closure 33.1%; `memcpy` and `memmove`
  23.9%, inside `alloc::fmt::format` (inclusive 2,741 samples, 36.7%);
  the allocator about 7%; `HashMap<FillId, _>` 2.3%.

## Plain causes

Line numbers are of `spinext/crates/spinext-timing/src/demo/frame.rs`
as this step leaves it.

1. **A move frame rebuilds every key and every map, for all 50,620
   instances.** `build` (line 304) runs the placing closure (lines
   338 to 445) once per instance and group clip, and for each instance
   hashes the 72-byte `Key` (fill, L bits, phase bits, clip) with the
   standard library's SipHash about six times: `index.get` (398),
   `cache.rasters.contains_key` and `index.insert` on the first
   sighting, `cache.rasters.remove` and `kept.insert` in the loop at
   492, and the `raster` lookup (`cache.rasters[&wanted[k]]`) while the
   `Instance` list is collected (line 511); plus a `HashMap<FillId, _>` lookup of
   the fill's box (361). On a move that is about 66% of the thread, 34
   ms a frame [M]. For it to be skipped: on a move frame (`frame_kind`
   gives `Move`: L, every phase and the shear bit-equal) with G still
   holding (`reguarded` false), every key, every culling and clipping
   decision and every raster are the previous frame's, and only the
   offsets change, every whole fill's d_i and every clipped fill's O by
   the same pan [I, from the code]. The builder would have to keep the
   previous frame's instance list and view, and produce the new frame
   by adding the pan to each offset, with no hashing and no map
   rebuilt. That is still a pass over the instances, of integer adds.
2. **A deep move still walks all 50,620 instances for 31 in view.** The
   same loop (line 448) first formats a `String` per instance,
   `format!("instance {n}")` (line 449), used only in error messages;
   then two `BTreeMap` lookups (anchor and fill), the placement and the
   box test, before culling 50,589 of them [I, from the code]. The
   `format!` alone is about 37% of a deep-move frame's thread, 4 ms
   [M]. For the pass to be skipped: L unchanged and G holding, so that
   the set culled is the previous frame's (G moves with a whole-pixel
   pan as the view does); the builder would keep the list of instances
   that survived culling. For the `format!` alone: the name made only
   on the error path.
3. **A transform change spends more on maps than on preparing.** On a
   zoom, `prepare` is 21% (29 ms) and `rasterize_all` with its walks
   11% (15 ms), but the maps are 28.5% (39 ms) and the rest of the
   per-instance pass 15% (21 ms): every key is new, so every one is
   hashed into `index`, probed in `cache.rasters`, inserted into
   `kept`, and the 50,620 boxes are inserted into `boxes` and then
   again into `cache.boxes` (`extend`, line 509) [I, from the code].
   What would make these skippable is design/012's pieces 3 and 4 (a
   transform stage that does not rebuild per-fill state); short of
   that, hashing fewer times per instance is a change to this code,
   not done here.

Waiting for the GPU is 14% to 18% of each frame [M], and `metal`'s own
CPU side (validation, frame tables, place items, encoding) is 1% to 6%
[M]: the renderer is not where a Paris frame's CPU time goes.

## Not known

- Run-to-run spread: one run of each block and one 10 s profile each;
  no medians over runs. The machine's load average was 2.42 at the
  first run's start; what else ran is not recorded here (D-41).
- How much of the hash cost is SipHash itself (a faster hasher) and how
  much is the number of lookups: no variant was timed.
- The split inside the placing closure: `place`, the culling test, the
  `BTreeMap` lookups and the `Key` construction are inlined into one
  symbol.
- Whether the owner's high load while panning in the demo is this:
  the demo's pan is the `move` frame, so it is likely [I], but the
  demo itself was not run (no window in this step), and it also
  presents and runs a display link.
- The deep-zoom and 2048² frames were not profiled; their shares are
  not known beyond the table's rows.
- Why `memcpy` under `format!` weighs so much more on deep-move (4 ms)
  than on move (about 1 ms for the same 50,620 strings) [M]: not known.
