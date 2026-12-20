# 015 — Spinext's retention layer, rasters only (design/012, piece 2)
Status: Approved (2026-12-18, D-64)
Answers: design/012 "Build order" item 2 (the intermediate interface
and a raster-only retention layer); the part of OQ-24 that places
reuse policy behind Shapeland's renderer abstraction; what design/011
needs from design/012 (D-52).
Build design under D-1 and D-51 of the second piece of the approved
design/012 (D-58).

## Summary

**The retention layer is a new pure-logic crate, `spinext-retain`,
depending only on `spinext-core`. It maps a caller's key to a
renderer-issued `RasterId`, prepares and rasterizes only on a miss,
in one `rasterize_all` per frame, and retires every raster the frame
just built did not request. The renderers gain one sibling trait in
`spinext-core`, `Intermediates` (the timeline's three queries and
`bytes`), with `TimelineValue` moved there; the `Renderer` trait is
unchanged. The demo's `RasterCache` moves onto the layer with pixels,
counters and release order unchanged; the harness's fixed-scene
blocks stay as they are, because each pins one renderer behaviour
with no reuse decision in it.**

What it buys: a single place for reuse policy, the `Preparer`
design/011 needs held across frames, and the interface pieces 3 and 4
extend. No frame kind is expected to get faster from the layer alone;
the zoom, rotate and fractional-pan frames may gain what design/011's
`Preparer` gives (below, "What to measure"). With the layer built and
the demo on it, design/014's tl4 and tl5 go ahead (D-73), though the
demo still waits for each frame.

## Terms

SPEC's terms and those of design/006, design/012 (handle, retention
layer, intermediate, timeline value, ready-at, busy-until) and
design/014 (value, issued, completed, in flight, fold, learned, layout
value) are used as defined there. In addition:

- **Key**: the caller's description of a raster's inputs. Two requests
  name the same raster exactly when their keys are equal. A key must
  determine the prepared fill bit for bit.
- **Request**: one key asked for while a frame is built. **Hit**: the
  layer holds a raster for the key. **Miss**: it does not; the
  caller's closure prepares the fill.
- **Want**: the index of a key in the frame's list of distinct keys,
  returned by a request; resolved to a `RasterId` at commit, by
  indexing what commit returns with it.
- **Commit**: the end of a frame's requests: one `rasterize_all` of
  the misses, then retirement.
- **Retire**: remove a raster from the layer's map because the frame
  just committed did not request it. A **retiree** carries a **tag**:
  the value of the last frame issued that could name it. It is **due**
  once completed reaches its tag.
- **Shift frame**: the demo's whole-pixel pan that reuses the last
  frame with moved offsets (`demo/frame.rs` 494-563); it makes no
  request.
- **Oracle**: today's `full` pass (`demo/frame.rs` 565-836) kept
  frozen in the tests, to compare frames built through the layer with.

Statements carry the file and lines they were read from; [M] marks a
measured figure with its report, [I] an inference. Files without a
directory are in `spinext/crates/spinext-timing/src/`.

## Context

design/012 (D-58) decides the model: the renderer issues handles and
keeps memory in its pools; a layer above it decides what is created,
when it is released and when it is stale; the layer is Spinext's
adapter below Shapeland's renderer abstraction (D-53), and its first
version holds rasters only, keyed by (path, rule, 2×2 part, phase)
(design/012 "The interface to the retention layer"). design/014
(D-61) built the timeline's queries (`completed`, `ready_at`,
`wait_until`, `InPlace::value`, `spinext-metal/src/renderer.rs`
1330-1391) and holds tl4 and tl5 "until a caller exists that does not
wait for each frame" (D-61). design/011 is held until design/012 is
reviewed (D-52); its `Preparer` does not exist in the code
(`spinext-core/src/prepare.rs` 59 has only `pub fn prepare`). dm5 made
the demo's move frame about ten times faster by skipping its maps
(`spinext/reports/dm5.md` "Result").

## Goals / Non-goals

Goals: the interface (handle types, calls, errors, owning crates); the
layer's policy; the `Preparer` held by the layer; the demo moved onto
it with pixels, counters and release order unchanged; a model test
against a shadow; the A/B that shows it costs nothing.

Non-goals: `FlatId`, `upload_flat`, `rasterize_flat` and levels
(pieces 3 and 4); a byte budget or keeping unused rasters (measured
first, Q4); lost handles after a failed command buffer (design/014 Q4
(a) panics); any change to `SPEC.md`, `COUNTERS.md`, the conformance
API (`PrepareFn`, `play`) or the `Renderer` trait; raster lifetime
classes (design/012 item 5).

## The inventory

**Conclusion: one caller holds a reuse policy across frames today,
the demo's `RasterCache`; it becomes the layer's first user. Every
other place that keeps rasters across frames is a harness block or a
conformance path whose retention is fixed by construction; each stays,
and the reason is in the table.**

| Where (read) | Key | What is kept | Released when | Cost per frame | Becomes |
|---|---|---|---|---|---|
| `RasterCache::rasters` (`demo/frame.rs` 292-306), filled in `full` (594-785) | `Key` (160-169): `FillId`, L's four f64 bits, the phase's two, and for a clipped fill d − O | `RasterId` and the clipper's shortened count (`Held`, 230-236) | keys the frame just built did not request, returned as `Built::stale` (781-785) and released by the caller after `token.wait()` (`demo/window.rs` 616-625; `workloads/bench_blocks.rs` 96-99, 250-258) | Paris 1280×800 move 80 µs `prepare_wall` (the shift frame); zoom 67,366 µs, mostly flattening and queueing [M, dm5.md] | the layer (step rl3) |
| `RasterCache::boxes` (238-244) | (L bits, `FillId`) | each fill's transformed control-point box, CPU | replaced at a change of L (786-792) | on a zoom part of the per-instance pass [M, paris-profile.md, cause 3] | stays in the demo: scene-side, not a renderer intermediate (OQ-23 item 1) |
| `RasterCache::last`, `guard` (274-306) | the scene's mark and view | the last frame; G | at the next full pass or error (470-472, 548-550) | the shift: a pass of integer adds | stays in the demo |
| `Stage` (886-997) | none | one renderer and its cache | `switch` drops both (919-927); `clear` releases all (931-934) | none | holds the layer instead of the map |
| `stages.rs` retained blocks, `damage.rs` `retained_pair` (159-170) | `FillId` (`BTreeMap`, `stages.rs` 319-325) | every fill's raster, made at block setup | never inside the block | none in the timed region | stays: retained by construction |
| `stages.rs` `full` (336-353), `paced.rs` `FullRedraw` (28-58) | `FillId` | the last frame's rasters | all of them, every frame, before `rasterize_all` | inside the timed region (`full`) or setup (`paced.rs` 54-58) | stays: the no-retention baseline |
| `churn.rs` `Churn` (229-326) | none | one id per frame and its token | the previous frame's id, after this frame's render, before waiting for the previous token (286-312) | `release_wall` row | stays: design/014's tl0 to tl5 A/B needs the block unchanged |
| `stages.rs` compaction block (230-258) | none | the scene's rasters for one frame | all, after `flush()` | `compaction` row | stays |
| `spinext-testkit/src/play.rs` `Held` (133-190) | `FillId` with `Arc<Fill>` | per fill, under `Reuse::Retain`, until its last use (244-261) | after the last frame using it, or every frame under `Rebuild` | not timed | stays: the conformance entry (`PrepareFn`) is protected (design/011 Q5) |

`demo/clip.rs` keeps nothing across frames: it is a pure preparation
for oversized fills (`demo/clip.rs` 1-6); its outputs are retained
through `RasterCache` under the `clip` part of the key. Inside the
renderers, `cpu` and `simd` keep rasters in a `BTreeMap` by id
(`spinext-cpu/src/lib.rs` 47-52, `spinext-simd/src/lib.rs` 38-48);
`metal` keeps them in its pool (`spinext-metal/src/batch.rs` 920-971):
renderer memory, which the layer never sees.

## Design

### Where each part lives

**Conclusion: handles and the new trait in `spinext-core`; the layer
in a new crate `spinext-retain` (std, no graphics dependency); the
demo's key and hasher-independent parts in the demo. Shapeland's
`Renderer` trait (`crates/render/src/renderer.rs` 33-41) is untouched
and the layer never appears in it.** (Q1, Q2.)

- `spinext-core`: `RasterId` (as today, `frame.rs` 17-20);
  `TimelineValue`, moved from `spinext-metal/src/model/timeline.rs`
  49-67 and re-exported at both old paths (`spinext_metal::renderer`,
  `renderer.rs` 111, and `model::timeline`), so `gpu_timeline.rs` 197
  and `timeline_model.rs` compile unedited [I]. Its field stays
  private; it gains a public `new(u64)`, and `ZERO`, `next` and `get`
  stay public, since `metal` issues values from another crate. The one
  unit-test helper that used the tuple constructor
  (`model/timeline.rs`, `mod tests`, `v`) calls `new` (D-67).
  design/014 "Portability notes" left that move to this piece. `Timeline<C>`, `Model` and
  `ScriptedQueue` stay in `spinext-metal::model`: they model `metal`'s
  pool, not a core concept.
- `spinext-core`: the `Intermediates` trait and `RasterBytes` (below),
  implemented by `cpu`, `simd` and `metal`.
- `spinext-retain` (new): `Layer`, `Want`, `Committed`, the word hasher
  (moved from `demo/frame.rs` 171-228). It depends on `spinext-core`
  only, so it is a pure-logic crate under CLAUDE.md's rule, and on
  `std` for `HashMap`.

### The handles

**Conclusion: the layer issues no handle of its own; callers put the
renderer's `RasterId` straight into `Frame` instances. A later
`FlatId` (piece 4) is a second renderer handle beside it.** (Q3.)

A raster is the only thing a handle names in this piece. design/012's
model (D-53) has two handles: `RasterId` and `FlatId`; there is no
handle for a transformed path or fill, a raster being the baked form
of a flattened path under a transform. What the brief calls "a
transformed fill" is, under D-53, a `RasterId` made by `rasterize_flat`
from a `FlatId` and (M, t); its key gains a source of kind "flattened
path at level s" (below). A layer-issued id would have to be mapped to
a `RasterId` per instance at every render, the per-instance pass dm5
removed from move frames.

### The calls

**Conclusion: the trait gives the layer what it needs from a renderer
without blocking; the layer's calls follow the frame: requests, one
commit, the value issued, releases when due.**

```rust
// spinext_core::timeline (moved; derives unchanged)
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct TimelineValue(u64);

// spinext_core::renderer
/// A raster's size as its renderer stores it, counted in the canonical
/// form: 16 bytes per entry, 4 per row start, 32 for its header. The
/// entries are those of the raster value on every renderer; the row
/// starts are the ones the renderer keeps (`cpu`, `simd`: the value's
/// rows + 1; `metal`: the rows its pool reserved for the fill, at least
/// those). `exact` once the number is final; else an upper bound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RasterBytes {
    pub bytes: u64,
    pub exact: bool,
}

/// What the retention layer asks of a renderer beyond `Renderer`.
/// Nothing here blocks except `wait_until`.
pub trait Intermediates: Renderer {
    fn completed(&self) -> TimelineValue;
    fn ready_at(&self, raster: RasterId) -> Result<Option<TimelineValue>, Error>;
    fn wait_until(&self, value: TimelineValue);
    fn bytes(&self, raster: RasterId) -> Result<RasterBytes, Error>;
}
```

- `metal`: the first three delegate to the inherent methods
  (`renderer.rs` 1343, 1360, 1382). `bytes` is new: exact from
  `SlotInfo`'s `entries` and `row_words` once learned (`batch.rs`
  893-906, 1138-1159); before that a bound from the queued fill's
  pieces and rows, the bound a flush adds to the pool's end
  (`renderer.rs` 1731, 1797) [I]. It never polls or waits. Errors:
  `UnknownRaster` as `ready_at`.
- `cpu`, `simd`: `completed()` is `TimelineValue::default()`, which is
  also issued, since they finish every call before returning (design/014
  "The public surface"); `ready_at` is `Some(default)`; `wait_until`
  panics above it, as `metal`'s does above issued (`renderer.rs`
  1382-1390); `bytes` is exact, from the raster's entries and rows [I:
  that their stored raster gives these counts in O(1) is not checked
  here; reading `spinext-cpu/src/lib.rs`'s `Raster` settles it].

```rust
// spinext_retain
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Want(u32);

pub struct Committed<V> {
    /// Each want's raster and the caller's value, in want order.
    pub rasters: Vec<(RasterId, V)>,
    /// Misses prepared and rasterized; their segments.
    pub prepared: usize,
    pub segments: usize,
}

/// A want's raster and value: `committed[want]`. The want is one this
/// commit's frame returned; another frame's want gives another
/// raster or panics.
impl<V> Index<Want> for Committed<V> { type Output = (RasterId, V); }

pub struct Layer<K, V = (), S = WordBuild> { /* map, frame list, misses, retirees, Preparer */ }

impl<K: Copy + Eq + Hash, V: Copy, S: BuildHasher + Default> Layer<K, V, S> {
    pub fn new() -> Self;
    /// A hit returns its want without calling `make`; a miss calls it
    /// once. A key requested twice in a frame is one want. On `Err`
    /// every request of the frame is dropped.
    pub fn request<E>(
        &mut self,
        key: K,
        make: impl FnOnce(&mut Preparer) -> Result<(PreparedFill, V), E>,
    ) -> Result<Want, E>;
    /// One `rasterize_all` of the misses in request order, then every
    /// held key not requested is retired, tagged with the last value
    /// given to `issued`. On `Err` nothing is rasterized, retired or
    /// kept: the layer is as before the frame's first request.
    pub fn commit<R: Renderer + ?Sized>(&mut self, r: &mut R) -> Result<Committed<V>, Error>;
    /// Drops the frame's requests (a frame abandoned before commit).
    pub fn abandon(&mut self);
    /// The value of the render that names the frame just committed.
    pub fn issued(&mut self, value: TimelineValue);
    /// The retirees, for a caller that releases them itself.
    pub fn take_retired(&mut self) -> Vec<RasterId>;
    /// Releases every retiree whose tag is complete; never waits.
    pub fn release_due<R: Intermediates + ?Sized>(&mut self, r: &mut R) -> Result<usize, Error>;
    /// Empties the layer, returning every raster held or retired.
    pub fn take_all(&mut self) -> Vec<RasterId>;
    /// Empties the layer without releasing (its renderer was dropped).
    pub fn forget_all(&mut self);
    pub fn len(&self) -> usize;
    /// The sum of `bytes` over the rasters held, and whether exact.
    pub fn bytes_held<R: Intermediates + ?Sized>(&self, r: &R) -> Result<RasterBytes, Error>;
}
```

`commit` needs only `Renderer`, so `build_frame` keeps its bound
`R: Renderer + ?Sized` (`demo/frame.rs` 409-418) and the tests that
pass `&mut CpuRenderer` and `&mut dyn Renderer` compile unedited [I].
`Preparer` is design/011's (its "The API before and after"); `V` is
the caller's per-raster value (the demo's shortened count).

### The policy

**Conclusion: a key names a raster by its inputs, never by its
whole-pixel offset; nothing is ever stale by content; a raster is
retired when the frame just built did not request it; the layer keeps
no budget in this piece, and reports bytes; releases happen when the
last frame that could name a raster is complete.** (Q3 to Q6.)

**Keys.** The layer is generic over the key; the contract is that
equal keys give bit-identical prepared fills. For the demo the key is
today's `Key` (`demo/frame.rs` 160-169), unchanged:

| Part | Why it is in the key |
|---|---|
| source: `FillId` (a path and its rule) | a path is immutable; an edit is a new source (design/012, ownership table) |
| L: the 2×2 part, f64 bits | the transform the fill is prepared under (M = L, `demo/frame.rs` 691-697) |
| phase f: two f64 bits | the fractional placement, applied to the path (688-690); a fractional move is a new raster (design/012, "Alternatives considered": re-placing at a fraction is not exact) |
| clip: d − O, for a fill clipped to G | the clipped polygon depends on the offset from G's origin (160-162) |

Not in the key: the whole-pixel offset d, which is the instance's
(`Instance::dx`, `dy`, `spinext-core/src/frame.rs` 107-124), so a
whole-pixel move is a new offset on the same raster; and the tile
size, since `rasterize` takes none (`spinext-core/src/renderer.rs` 38)
and the demo keeps every raster on a tile change (`demo/view.rs`
496-497). design/012's key "(path, rule, 2×2 part, phase)" omits the
clip part the demo's clipper added (D-59, D-60); the layer's contract
covers it. For pieces 3 and 4 a key adds the source kind and the level
s, and the phase becomes R10's translation t (design/012 "Proposed
wording").

**Staleness.** By the contract, a held raster is never stale: a
changed input is a different key, which misses; the old key is
retired when a frame stops requesting it. A scene whose fills are
replaced is cleared (`take_all`), as `RasterCache::take_all` does
(`demo/frame.rs` 324-332); a renderer switch calls `forget_all`.

**Eviction.** Options: **(a)** retire every key the frame just
committed did not request (today's rule, `demo/frame.rs` 764-785);
(b) keep unused rasters for N frames; (c) a byte budget, least
recently used first. **Pick (a)** (Q4): it migrates byte for byte, and
it keeps the bench blocks meaningful: they alternate two views
(`workloads/bench.rs` 6-12), so under (b) with N ≥ 1 every zoom,
rotate and fractional-pan frame would hit and the blocks would stop
timing a transform change [I]. (b) and (c) need a measurement of how
often real view sequences return to a key, which nothing has recorded.

**Budget and the pool.** The layer holds no budget; `bytes_held`
reports. `metal` compacts when a release makes holes exceed the live
size (`batch.rs` 1161-1175); under (a) a Paris zoom frame retires all
50,620 rasters, and the pool compacts on every second frame [M,
gpu-levels.md "Part B"]. That cost is the renderer's and is what
design/012's "raster lifetime classes" experiment measures; the layer
does not try to steer it.

**Release order.** Retirees are listed in the map's iteration order,
the order `Built::stale` has today (781-785), because the map, its
hasher and its insertion sequence are today's [I]. The order decides
which header slot each next raster takes (`batch.rs` 1087-1106, the
last released first) and, after a compaction, the pool's layout
[M, gpu-levels.md "Part B"]; keeping it keeps `PoolLog` and the
layout equal, which the migration's test checks.

**Release timing.** Options: **(a)** tag each retiree with the value
of the last frame issued (which named it; the frame just committed
does not); `release_due` releases those whose tag is complete and
never waits; a caller may instead take them and release them itself;
(b) release at `commit`; (c) leave timing entirely to callers. **Pick
(a)** (Q5). Under design/014's tl4 `release` never waits (`renderer.rs`
2843-2869), so neither (a) nor (b) blocks; (a) releases a retiree
once the frame that last named it has completed, and the demo, which
waits for each frame before releasing (`demo/window.rs` 618-625),
releases the same ids in the same order at the same point.

**What it needs from tl4 and tl5.** From tl4: `release` that never
waits; with it a frame's retirees may be released right after its
render is issued (step rl5). The demo waits for each frame, so that
move gains it nothing and costs about 2% of CPU time on Paris 2048²
deep-zoom; it stays out until a caller does not wait per frame
(D-82). From tl5: nothing directly; a caller that queues the next
frame's misses while the last flush runs gains from it.

**Errors.** A miss whose closure fails (R17, the clipper's refusal,
`demo/frame.rs` 672-701) returns the closure's error and drops the
frame's requests; a refused batch (`rasterize_all` checks every fill
first and retains none on error, `spinext-core/src/renderer.rs` 50-56)
fails `commit` with the renderer's `Error` and leaves the layer as it
was. Both are what `build` promises today: "on an error the cache and
the renderer are as they were" (`demo/frame.rs` 398-401). A render
that fails after `commit` leaves the new rasters held, as the demo does
today (`demo/window.rs` 606-614). A failed command buffer panics where
the timeline first sees it (design/014 Q4 (a)); with design/012's
later "failed values", the layer would drop every handle whose
ready-at is at or after the failed value and let the next frame's
requests miss.

### Five points of design/014 the layer touches

**Conclusion: the layer needs no particular outcome of any of the
five; the owner settled all five in design/014's amendment before tl4
(D-67, D-71, D-72), and the layer's tests exercise the cases they
describe.**

| Open point | What the layer does | Needs of each outcome |
|---|---|---|
| Gap 1: releasing a queued fill | it retires only rasters a committed and issued frame named, whose fills that render flushed; a queued fill is released only by `take_all` after a failed render | settled (D-71): the release drops the fill from the queue and submits nothing, so `release_due`'s "never waits" holds in every case |
| Gap 2: a pending release across a compaction | a Paris zoom frame retires 50,620 rasters, which under tl4 are pending while the compacting flush runs: the layer's workload is where it shows | settled (D-72): pending releases are settled before a compaction is encoded, in the compacting flush's one counted wait; the layer's GPU test (rl2-t, `gpu_gap2_releases_across_a_compaction`) runs this sequence |
| Gap 3: `ready_at` and the layout value | it reads no raster on the CPU; `ready_at` is only a scheduling hint (a frame naming a raster needs no CPU wait: the GPU orders it) | settled (D-72, step tl3a): `ready_at` is the later of the writer's value and the layout value, so a later fallback (piece 4) keeps the old raster slightly longer after a compaction |
| Lists of values where one wait per pending command buffer is counted (tl2's departure) | it counts no wait itself | settled (D-72): design/014 states the lists tl1 to tl3 built |
| The value type's methods | needs `Ord`, `Copy`, `Default` | settled (D-67): `TimelineValue::new(u64)` is public in `spinext-core`; `ZERO`, `next` and `get` stay public |

### The `Preparer`

**Conclusion: the layer owns one `Preparer` (design/011) and lends it
to the miss closure, so the lookup comes first and a hit prepares
nothing. design/011 can go ahead now; its step rs1-h must land before
the layer's step rl1.** (Q7.)

In `full` today the lookup already precedes preparation: `index`, then
`cache.rasters.get`, and `prepare` only when both miss (`demo/frame.rs`
663-705). The layer keeps that order and adds the `Preparer`: the
closure receives `&mut Preparer` and calls `Preparer::prepare` where it
calls `spinext_core::prepare` today (699). The clipper prepares by its
own copy (`demo/clip.rs` 10-20) and ignores the `Preparer`. One
`Preparer` per layer, on the layer's thread; design/011's `Send` and
one-per-thread rules (its "Several threads") leave threads to a later
design (design/012 "Threads").

What design/011 needs from this design: a caller that holds a
`Preparer` across frames (D-52). That is the layer. design/011's text
stands: its Q5 (a) ("a caller moves when it needs the gain") covers
the layer as that caller, and its prerequisite sq1 is committed
(`9f0464a`). D-52's condition, design/012's review, is met (D-58).

## Migration

**Conclusion: the demo moves in one behaviour-preserving step (rl3):
`RasterCache::rasters` becomes a `Layer<Key, Held>`, everything else
in `RasterCache` and `Stage` stays, and `Built::stale` is filled from
`take_retired`. Every existing test stands unedited.**

What rl3 changes in `demo/frame.rs`: `full`'s `index`, `wanted`,
`fresh`, `fresh_shortened`, `kept` and the stale filter (594-597,
663-711, 754-785) become `request`, `commit` and `take_retired`; the
shift path (`shift`, 501-563) is untouched and makes no request, so a
move frame does exactly what it does today; `Stage::switch` calls
`forget_all` (919-927); `take_all` delegates (327-332). The demo's
`Key` and `Held` stay; the word hasher moves to `spinext-retain` and
the demo names it.

Unchanged, and so not edited: the private fields the tests read
(`full_only`, `shifted`, `last`, `demo/frame.rs` 1623, 1642, 1844),
`RasterCache::len`, `is_empty`, `guard`, `take_all`, `Built`'s fields,
`build_frame`'s and `build_frame_guarded`'s signatures, `Stage`'s
methods. The tests this protects: every test of `demo/frame.rs`
(1077-1870, including `a_switch_drops_the_rasters`,
`the_fast_path_builds_the_full_pass_frames`,
`gpu_sheared_and_multiapp_frames_equal_cpu`), `bench_blocks.rs`'s
`the_frames_are_of_their_kinds` (311-), the harness's pixel checks
(each `bench` block compares its frames with `cpu`'s or `simd`'s,
paris-profile.md "What was run"), and the whole `spinext-metal` suite,
which rl3 does not touch.

The harness's other blocks do not move (Q6): the retained and damage
blocks rasterize once by construction; `full` and `FullRedraw` are the
no-retention baseline, whose timed region a layer would only lengthen;
`churn` must stay identical across design/014's A/B (tl0 against tl5);
`play` is the conformance entry.

## Steps

**Conclusion: eight steps, four of them tests or a measurement; rl0, rl1 and rl3 preserve behaviour; rl5
changes when the CPU waits and stays out while every caller waits for
each frame (D-82).** Each ends with
`scripts/presubmit.sh` green and, where a GPU crate is touched, the
`spinext-metal` and `spinext-timing` GPU suites with
`SPINEXT_REQUIRE_METAL=1` (D-21) and the corpus. Tests come from an
agent other than the builder (design/003, D-19; D-19's exception
covers only optimizations, and rl0 adds behaviour).

| Step | What | Kind | Needs | Must pass |
|---|---|---|---|---|
| rl0 | `TimelineValue` to `spinext-core` with re-exports; `Intermediates`, `RasterBytes`; impls for `cpu`, `simd`, `metal` | behaviour-preserving; `bytes` new | nothing | every existing test unedited; rl0-t |
| rl0-t | tests of `bytes` and the trait on the three renderers | tests only | rl0 | exact `bytes` for Glyph's fills and the corpus: on `cpu` and `simd` equal to the formula on `raster_value`; on `metal` the entry term equal to it and the row starts those of the pool's slot, at least the value's and within the fill's row bound; on `metal` a bound ≥ the exact size while queued; the trait's queries equal the inherent ones |
| rl1-t | the layer's seeded model tests (Testing plan), committed ignored | tests only | nothing | they compile against rl1's signatures |
| rl1 | `spinext-retain`: `Layer`, the hasher, `Preparer` held | new crate | design/011 rs1-h committed | rl1-t un-ignored; `cargo tree -p spinext-retain` shows only `spinext-core` |
| rl2-t | the oracle and the equality tests in `demo/frame.rs`'s tests, and the GPU sequence for gap 2 (held until tl4) | tests only | rl1 | pass against today's demo |
| rl3 | the demo's `RasterCache` on the layer | behaviour-preserving | rl1, rl2-t | every existing test unedited; rl2-t |
| rl4 | the A/B (below) | measurement | rl3; benchmarking allowed | its verdict, reported |
| rl5 | the caller releases a frame's retirees right after `render_in_place` (the demo: `Built::stale` before the wait, D-80); out while the demo waits for each frame (D-82), applied by `git cherry-pick c27f34a` | changes when the CPU waits | tl4 and tl6 built | existing tests; rl2-t's gap 2 case |

## Testing plan

**Conclusion: the layer is a pure model tested by seeded sequences
against a shadow on every host; frames built through the layer equal
frames built by the frozen oracle, with the same releases in the same
order and the same counters; `cpu`, `simd` and `metal` make the same
decisions and the same bytes (R46).**

- **Model (rl1-t).** A fake renderer implementing `Renderer` and
  `Intermediates`: ids never reused, a release of an unknown id an
  error, fills refused on a scripted predicate, values issued per
  "render", completions delivered in any order (completed advancing
  only over a prefix, as `Timeline` does, `model/timeline.rs` 112-263).
  Operations: request (hit or miss; the closure fails on a scripted
  key), duplicate request, commit (accepted or refused), abandon,
  issued, completions, `release_due`, `take_retired`, `take_all`,
  `forget_all`. 200 operations a run, 10,000 seeds, as design/014's
  model tests. The shadow is a `BTreeMap` from key to the fill it was
  made from. Invariants after every operation:
  L1 every raster the layer holds or retires is held by the renderer,
  and nothing it released is; L2 a hit calls no closure; L3 after
  commit, want w resolves to the raster made from w's key, and two
  requests of one key in a frame give one raster; L4 after a failed
  request or commit, the layer and the renderer equal their state
  before the frame; L5 a retiree is released once, never by
  `release_due` before its tag is complete; L6 the keys held are
  exactly the last committed frame's; L7 `bytes_held` is the sum of
  the renderer's `bytes`. Mutations each shown failing: retiring a
  requested key; `release_due` ignoring the tag; commit keeping misses
  after a refusal; the closure called on a hit.
- **Equality with the oracle (rl2-t).** Today's `full` frozen in the
  test module (design/011's oracle pattern). On the snippet, Tiger
  (when present) and a multi-app scene, over the scripted views of
  every bench kind and seeded mixes of moves, zooms, rotations,
  fractional pans and scene clears: the layer's `Built` equals the
  oracle's field by field, `stale` in the same order; on `cpu` and on
  `metal` the frames' bytes equal and, on `metal`, `FrameLog`,
  `FlushLog` and `PoolLog` equal after each frame (two renderers driven
  in lockstep).
- **The three renderers (R46).** The same sequence through the layer
  on `cpu`, `simd` and `metal`: the same hits, misses and retirees per
  frame, and frames equal to `cpu`'s.
- **Gap 2 (rl2-t, ignored until tl4).** On `metal`, Paris-shaped churn
  (a frame retiring every raster) with `release_due` after an unwaited
  render: each frame's pixels equal `cpu`'s, and the run records that
  a compaction was in flight at some release.

## What to measure

**Conclusion: design/012's table names no experiment for this piece
("What to measure", lines 617-624). Its experiment is an A/B of the
demo's `bench` blocks, dm5's builder (A, the commit before rl3)
against the layer (B, rl3), judged on back-to-back `frame_wall`,
`frame_cpu` and `prepare_wall`; it passes if no such row is
established slower. The piece is pure groundwork if none is
established faster, which is the expected result unless design/011's
`Preparer` is in B and not in A.**

- Method: design/009 as amended (D-44 to D-47): binaries by
  `spinext/scripts/build-rev.sh`, `compare --runs 16 --blocks bench`,
  the drift and near-zero guards, tables to `spinext/reports/data/rl4/`.
- Blocks: all twenty `bench` blocks without markers (Tiger and Paris,
  1280×800 and 2048×2048; move, zoom, rotate, fracpan, deep-move,
  deep-zoom). Move and deep-move frames take the shift path and should
  not move at all; zoom, rotate and fracpan frames run the layer over
  50,620 requests on Paris.
- If rs1 (design/011's restructure) lands between A and B, the
  comparison mixes two changes. Pick: A and B both after rs1-h and
  rs1, so the rows show the layer alone; the `Preparer`'s gain is
  design/011's own A/B.
- **The GPU's clock.** A GPU row of a block whose CPU time per frame
  changes is timed at another clock level: the GPU has six levels from
  389 to 1,296 MHz, a light job paced at 120 Hz settles at the lowest,
  and on Paris zoom a shorter CPU build makes the same frames about 12%
  slower on the GPU [M, gpu-levels.md "Part A", "Part B"]. So GPU rows
  (`gpu_cb_plain`, the stage rows) are reported, not judged, for this
  piece; a block the drift guard withholds is reported with its probes,
  as dm5.md did. Tiger's frames are light (0.8 to 5.4 ms, dm5.md
  "Result"), so its GPU rows are the most exposed [I].

## Portability notes

**Conclusion: the layer's policy and model are core-portable and free
of Metal; `bytes`, the pool and the timeline's polling are Spinext's;
Forma never sees a handle or a value.**

- Core-portable: `spinext-retain` (keys, wants, retirement, tags) and
  `Intermediates` as an interface; `TimelineValue` is the counterpart of
  Fuchsia's fences (OQ-32). The crate needs `std` for its map; Fuchsia
  components have `std` [I].
- Spinext's: what `bytes` measures (the canonical raster layout,
  `spinext-core/src/layout.rs` 220-251), the pool and its compaction,
  and polling a Metal command buffer.
- Forma: a Spinext adapter behind `shapeland_render::Renderer` would
  hold the layer inside it; Forma, behind the same trait, keeps its own
  retained form and is not modified (background.md "Portability to
  Fuchsia"; D-53).

## Alternatives considered

- **The layer inside `spinext-core`**: `no_std` gives it only
  `BTreeMap` without a new dependency; at Paris's 50,620 requests a
  frame, the map was the largest CPU cost before dm5 (paris-profile.md
  "Where the measuring thread's time goes").
- **The layer inside the demo**: no other user could reach it, and
  pieces 3 and 4 put levels in it (design/012 item 4).
- **Layer-issued ids**: a mapping per instance at every render.
- **Moving every harness block**: lengthens timed regions that measure
  stages, and breaks the churn A/B.

## Open questions introduced

None. OQ-24 stays open for the handover of pixels to wgpu and the
scene mapping.

## Questions for the owner

**Q1. Where the layer lives.** (a) A new crate `spinext-retain`,
depending only on `spinext-core` (pick: pure logic, reachable by the
demo now and by a Shapeland adapter later, free to use `std`'s map);
(b) in `spinext-core` (`no_std`: a slower map or a new dependency);
(c) in `spinext-timing` beside the demo.

**Q2. How the layer reaches the timeline.** (a) A sibling trait
`Intermediates` in `spinext-core`, with `TimelineValue` moved there
(pick: the `Renderer` trait and the conformance suite are untouched);
(b) default methods on `Renderer`, which changes the trait every conformance test runs through for queries only the layer calls; (c) a concrete enum of the three
renderers in the layer.

**Q3. The key.** (a) Generic, the caller's type under the contract
that equal keys give bit-identical prepared fills (pick: the demo's
key moves unchanged; pieces 3 and 4 extend it); (b) one fixed key type
in `spinext-retain`; (c) a 64-bit digest, where a collision draws the wrong raster with no error.

**Q4. Eviction in this piece.** (a) Retire what the frame just built
did not request (pick: byte-for-byte migration, and the bench blocks
keep timing transform changes); (b) keep unused rasters N frames; (c)
a byte budget, least recently used first. (b) and (c) wait for a
record of how often views return to a key.

**Q5. When retirees are released while tl4 is held.** (a) Tagged with
the last issued frame, released by `release_due` once complete, or
taken by a caller that releases them itself (pick: the demo's calls
and order are unchanged; nothing waits on the frame being built); (b)
at `commit`; (c) left to callers.

**Q6. Which callers move.** (a) The demo, and through `Stage` the
`bench` blocks (pick: the only reuse policy today); (b) every harness
block too; (c) also the testkit's `play`.

**Q7. design/011.** (a) Approve it now; rs1-h before rl1, so the layer
holds a `Preparer` from its first commit (pick: D-52's condition is
met and the layer is the caller it waits for); (b) build the layer
without a `Preparer` and add it with rs1.

**Q8. `bytes` before a raster is read back.** (a) An upper bound,
flagged not exact (pick: never blocks, and the layer only reports it);
(b) `None` until exact; (c) the renderer's actual memory, capacity
included, which differs between the three renderers. Under (a) the
exact number still counts what the renderer stores for the raster, so
`metal`'s may exceed the other two's by the row starts its pool
reserved and the raster does not reach (D-68); unused capacity of the
buffers that hold rasters is in none of them.

## What approval covers

The picks above (or the owner's answers); the interface as written:
`TimelineValue` moved to `spinext-core` with re-exports,
`Intermediates` and `RasterBytes`, their implementations in `cpu`,
`simd` and `metal`; the crate `spinext-retain`; steps rl0 to rl4 and
the testing plan; the A/B. rl5 is approved in principle and built only
after tl4 is approved and built.

It does not cover: any change to the `Renderer` trait, `SPEC.md`,
`COUNTERS.md`, the conformance API or any existing test; design/011
(its own approval, Q7); the amendments to design/014; a budget or any
eviction other than Q4's pick; moving harness blocks other than
`bench`. A step that finds it needs one of these stops and asks.

## Not known

- Whether `cpu`'s and `simd`'s stored rasters give `bytes` in O(1):
  reading their `Raster` types settles it.
- Whether `metal`'s per-fill piece count bounds its entries exactly as
  the flush's bound does (`renderer.rs` 1731, 1797): rl0-t's bound test
  settles it.
- What the layer costs per request against today's maps: rl4's A/B.
- How often real view sequences return to a key that (a) retires,
  which would justify Q4 (b) or (c): no recording of view sequences
  exists.
- Whether the release order the layer keeps matters to GPU time
  anywhere: diag1 found no effect on Paris zoom (gpu-levels.md "Part
  B") and did not look further.
- Code against documents: design/014 cites the demo's release after
  `token.wait()` at `demo/window.rs` 378-385; it is at 616-625 now.
  design/012's key "(path, rule, 2×2 part, phase)" lacks the clip part
  the demo's key has (`demo/frame.rs` 160-169). Neither changes a
  decision.
