# 018 — The level crossing under the second preparation, and the costs taken with it
Status: Draft
Answers: none; amends design/017 (Approved) in its layer's level rule,
`FlatRenderer` and the demo; raises OQ-43.

## Summary

**A frame that changes the layer's level costs 1.3 to 2.3 times the
first preparation's zoom frame because it flattens, validates twice and
uploads every path in view and inserts each into two trees; nothing of
it overlaps. This design (1) splits the crossing block into one block
per frame kind, so that crossings can be judged; (2) keeps the level
left behind until a third level replaces it, so that a zoom that
returns finds its paths; (3) keeps the layer's per-flat segment counts
in an append-only vector; (4) validates each path and each placement
once, the renderer accepting a witness only a validation constructs;
(5) if the owner amends D-57, flattens a frame's misses on threads the
demo lends. Flattening ahead of a crossing is not built; overlapping
CPU and GPU work inside a frame goes to its own design (OQ-43).**

Expected [I, "Steps"]: on Paris 1280 × 800 a returning crossing from
about 85 ms to about 40 ms; a crossing to a level not held from about
85 to about 60 to 70 ms with threads (75 to 80 without); the zoom frame
from 33.2 to about 31.5 ms.

## Terms

design/017's terms (level, flat fill, arena, figures, `FlatId`, flat
map, `Placed`, P, I, corner box) are used as defined there. Added:

- **Crossing frame**: a frame whose `begin_frame` returns a level other
  than the current one. **Cold crossing**: one to a level whose flats
  the layer does not hold. **Reversal**: one to a level it holds.
- **Kept level**: the level left behind at the last level change, whose
  flats stay held (this design); **levels kept** (1 or 2) is a layer
  setting, 1 being design/017's behaviour.
- **Witness**: a value whose fields are private to `spinext-core` and
  which only a validation constructs: `CheckedFlat` (a `FlatPath` and
  its figures) and `CheckedPlaced` (a `Placed`, its `PlacedBounds` and
  the figure fields `validate_placed` read).
- **Set-up frame**: an untimed frame drawn inside a sample before its
  timed frame, so that every timed frame is of one kind.
- **Lent threads**: threads the embedder (the demo) owns and lends for
  one frame's flattening (D-40).
- Marks: [R] read, with file:line in `spinext/crates/` as merged at
  `8e860d1`, or a document's section; [M] measured, with its
  report; [I] inferred, with its basis. Profile shares are estimates:
  two of them were wrong when measured ("Context").

## Context

**The crossing is the one frame of a continuous zoom the second
preparation makes slower than the first, and the measurements that
would judge a fix cannot be read from today's block.**

- design/017 (Approved, D-89) keeps flat
  paths per (path, level) and transforms them on the GPU. After q1 to
  q3 and q5's second item, a Paris 1280 × 800 zoom frame takes 33.2 ms
  against the first preparation's 66.7 ms [M, `second-loop-speedups.md`].
- The `bench-second` crossing block alternates home (A) and 4 × home
  (B), so every frame crosses: Paris 2 and 8, Tiger 8 and 32 at 1280 ×
  800 [M, `gpu-transform-g7.md` "The level crossing"]. Its two frames
  cost differently and its median falls on either; `crossing_split.py`
  takes each run's samples by parity [R, `data/g7-bench-second/
  crossing_split.py` 1-6]. After q5b: Paris 1280 × 800 56.1 and 85.5 ms,
  Tiger 1280 × 800 about 3.3 and 6.0 ms [M, `second-loop-speedups.md`
  q5]. Paris 2048² was not split after g7 (70.4 and 113.0 ms at g7 [M,
  `gpu-transform-g7.md`]).
- A continuous zoom crosses once per doubling of ‖L‖_F inward and once
  per factor of four outward [R, `layer.rs` 378-391, design/017
  "Levels in the layer"].
- **Estimates that failed**: pf3 put the flat map's tree search at 4.6
  ms of a zoom frame; q4's hash map made the frame 14% slower, and q5's
  direct arena write gave no gain on the 10.8 ms `upload_flat` row [M,
  `second-loop-speedups.md` q4, q5]. Every gain below is therefore [I]
  with the measurement that would show it false.

## Goals / Non-goals

Goals: a crossing block per frame kind with usable verdicts; returning
crossings at about the cost of the steady frame; cold crossings shorter
on the render thread; one validation of each path and placement with
the kernels' safety rules intact; bytes unchanged for a given level
sequence (R46); no existing test edited.

Non-goals ("What stays out"): placement reuse (OQ-42); anything about
the first preparation; flattening on the GPU; the tighter bound P'
(D-85 Q4); a hash for the layer's flat map (q4); overlapping a frame's
CPU and GPU work (OQ-43); fast variants (D-55).

## Design

### 1. Where the crossing frame's time goes

**Conclusion: of the dearer Paris crossing frame's 68.6 ms of CPU, about
44 ms is per-path work a steady frame does not do: `flatten` 20.5,
`upload_flat` 10.8, `validate_flat` twice 6.3, the layer's
`flat_segments` inserts 6.6 [M shares, `second-loop-profile-2.md` "The
crossing's dearer frame"]. The rest is a zoom frame's work. CPU and GPU
add.**

| Row (frame A, 50,620 paths, after q3) | ms [M share, I ms] | Code [R] |
|---|---|---|
| `flatten` in the miss closure | 20.5 | `demo/frame.rs` 1061 |
| `upload_flat` (word vectors, copy, record) | 10.8 | `metal/renderer.rs` 3386-3397; `metal/flat.rs` 507-532 |
| `validate_flat` in `request_flat`, in `upload_flat` | 3.2, 3.1 | `layer.rs` 93; `renderer.rs` 3387 |
| `finish`: `flat_segments` inserts (`BTreeMap<FlatId, u32>`) | 6.6 | `layer.rs` 358 |
| `finish`: held map, flat map inserts, retirees | 3.1 | `layer.rs` 318-365 |
| flat map search | 5.5 | `layer.rs` 85 |
| queueing, placing, pass and culling | 8.8 | |
| render (tables, flush, `learn_complete`, encoding) | 5.1 | |
| rest of commit, releases | 1.8 | |

Frame A's wall was 89.5 ms with 16.2 ms `gpu_cb_plain`; frame B (20,592
paths) 59.1 ms, 40.5 CPU, 14.9 GPU, and B holds the arena's compaction
[M, same section]. Releasing the old level is cheap since q1: retired
flats are released by `release_due_flat` through `ArenaBook::release`, a
hash lookup [R, `layer.rs` 558-588, `metal/flat.rs` 365-374].

Which frame is dearer: on Paris the one back to A, which flattens all
50,620 paths [I, fill counts; `gpu-transform-g7.md`]; on Tiger B, whose
level 32 gives 127,930 placed segments against A's 69,751 [I, from
`runs.tsv` items `segments_placed_A`, `_B`; not separated by a profile].

### 2. The crossing: which options, combined how

**Conclusion: keep the level left behind (levels kept 2) with a level
rule that prefers a held level, built first; then, if the owner amends
D-57, flatten misses on lent threads; flattening ahead is not built.
The kept level removes all per-path work from a reversal; threads
shorten a cold crossing; neither makes a cold crossing free.**

#### (a) Keep the level left behind (pick, first)

- **Rule.** `begin_frame(max_norm)`: if the current level ℓ fits
  (max_norm ≤ ℓ and max_norm > ℓ/4), ℓ; else if the kept level ℓ' fits by
  the same test, ℓ'; else the smallest power of two at least max_norm,
  as today [R, `layer.rs` 378-391]. At a successful commit that changes
  the level: to ℓ', the two swap and nothing is retired; to a new level,
  the kept level's flats are retired (tagged, released by
  `release_due_flat` as today) and ℓ becomes kept. With levels kept 1
  the rule and every count are today's.
- **Why the preference.** Without it a return rarely lands on ℓ':
  from level 8, a norm of 1.9 gives `pow2_at_least` 2, but from 16 a
  norm of 0.9 gives 1, not the 2 left behind [I, the rule]. A held
  level that fits serves within the band design/017 already accepts for
  the current level: up to twice the segments [R, design/017 "Levels in
  the layer"].
- **What is held** [M, g7 `runs.tsv` items `flat_bytes_held_A`, `_B`,
  run 1], arena bytes of both levels together: Paris 1280 × 800 10.63 +
  6.01 = 16.6 MB; Paris 2048² 11.99 + 4.73 = 16.7 MB; Tiger 1280 × 800
  0.56 + 1.02 = 1.58 MB; Tiger 2048² 0.77 + 1.33 = 2.10 MB. Bookkeeping
  adds about 0.3 KB a flat in the renderer's record and the layer's map
  [I, `FlatFigures` and `ArenaRecord` fields, `core/flat.rs` 610-641;
  not measured]: about 6 MB for B's 20,592 on Paris.
- **When released**: when a level neither current nor kept becomes
  current; `take_all_flats` and `forget_all` include the kept level.
- **What a reversal gains**: flatten, both validations, upload and the
  segment-count inserts; it still misses every raster (keys carry L
  and the level, `frame.rs` 1041-1050) and places every fill, so it
  costs about a zoom frame at that view [I].
- **The layer.** `flats` becomes one map per held level (current, kept);
  `request_flat` searches the frame level's map. `flats_held` and
  `flat_bytes_held` count both levels. New: `Layer::set_levels_kept(n)`
  (1 or 2, panics otherwise; called between frames), `levels_kept()`.
  Default 1.
- **The demo.** `Stage::set_levels_kept(n)` passes it through; the
  window's render thread and the `bench-second` blocks set 2; every
  other stage keeps 1. With 1, `second_layer_across_levels`,
  `second_frames_over_levels` (`demo_second.rs`) and
  `level_change_retires_flats` (`flat_layer.rs` 476) hold unedited; with
  2 the first two would fail (levels 2, 8, 16, 16, **8**, 1 against the
  test's 4 at the fifth frame, and `flats_released` counts) [I, the rule
  on the test's norms] (Q3).
- **Bytes.** The level is an input; both stages of a `bench-second`
  check set the same levels kept, so they replay one level sequence [R,
  `bench_second.rs` 17-22].

#### (b) Flatten on lent threads (pick, after (a), only with Q2's amendment)

- **D-57** picked "no flattening threads"; design/012 "Threads for
  flattening" fixed the shape if a frame kind later shows flattening as
  its long pole: the layer's pure functions on threads the embedder
  lends, contiguous ranges, outputs concatenated in order (fp1's
  method) [R]. The cold crossing is that frame kind: `flatten` is 20.5
  of its 68.6 ms of CPU [M, pf3].
- **What the crates allow today.** `flatten` and `validate_flat` are
  pure, in `no_std` core [R, `core/flat.rs` 238, 676]; `FlatPath` holds
  `Vec`s and plain fields, so it is `Send` [I, auto traits];
  `MetalRenderer` is not `Send` [R, `renderer.rs` 846]; the layer calls
  `make` inside `request_flat`, inside the frame's request loop [R,
  `layer.rs` 79-99; `frame.rs` 1056-1061], so today nothing can run
  ahead of the loop.
- **Shape.** The demo's full pass becomes two loops. The first decides
  each instance's cull, clip and key as today and collects, in
  instance order, the fills not clipped whose path the layer does not
  hold at the frame's level (new read-only `Layer::flat_held(path) ->
  bool`, at the pending level). If they number at least a threshold
  (256 [I: fp1 found thread start-up equal to the work below about 0.1
  ms]), they are cut into contiguous ranges and run on
  `std::thread::scope` threads plus the render thread, each computing
  `CheckedFlat::new(flatten(..))` (section 3's witness, step h2); results join by
  index on the render thread. The second loop requests as today, its
  `make` taking the result from that vector (`request_flat_checked`,
  section 3). Uploads keep request order, so `FlatId`s, tables and bytes
  are those of one thread [I]; a test pins it (R46, R47 item 10).
- **Not in Spinext's crates**: `spinext-retain` and `spinext-core` gain
  no thread; the threads are the embedder's (D-40). The deadline D-40
  passes through is not applied by scoped threads (Not known).

#### (c) Flatten ahead of the crossing (not built)

Predicting the next level is easy inward (2ℓ once the norm nears ℓ)
and hard outward (the level falls to `pow2_at_least`, ℓ/4 or lower, and
paths now culled come into view [M, B culls 30,028 of 50,620 Paris
fills, `runs.tsv` `fills_culled`]). On the render thread it moves the
cost into the frames before the crossing (spreading 44 ms over ten
frames adds 4.4 ms to each [I]) and a wrong guess spends that CPU and a
level's memory for nothing; on lent threads it is (b) started earlier,
which (b)'s two loops can grow into later. Left out.

#### Order

(a) with (d), then section 3's single validation, then (b) if Q2
allows: (a) is the largest and surest gain on its kind
and changes one crate's policy; (b) needs a decision and reshapes the
demo's loop.

#### (d) The segment counts in a vector (taken with (a))

`flat_segments` (`BTreeMap<FlatId, u32>`, `layer.rs` 193) is written at
every upload (358) and read only when a closure returns a `FlatRef`
other than the last given (429). Ids are issued increasing [R,
`flat_renderer.rs` 17-19], and a commit's uploads follow every held
id, so a `Vec<(FlatId, u32)>` per held level, appended in order and
searched by binary search, holds the same pairs; it is cleared where
the tree is. Same n for every id: a D-83 item 1 change, built here
because (a) splits it per level.

### 3. Validation done twice

**Conclusion: witness types (pick). `CheckedFlat` and `CheckedPlaced`
are constructed only by `validate_flat` and `validate_placed`; two new
trait methods take them, with default bodies that validate again, so
`cpu` and `simd` change nothing; `metal` overrides both and validates
nothing twice. The renderer still compares the witness's figure fields
with the record's, nine words a fill.**

Today [R]: the layer runs `validate_flat` in `request_flat`
(`layer.rs` 93) and `metal` again in `upload_flat` (`renderer.rs`
3387); the demo's closure runs `validate_placed` (`frame.rs` 1066) and
`metal` again in `rasterize_placed_all` (3417). pf3 puts the renderer's
at 1.76 ms of a zoom frame and 3.1 ms of crossing A [M shares,
`second-loop-profile-2.md`].

```rust
// spinext-core flat.rs: fields private; no other constructor
#[derive(Clone, Debug, PartialEq)]
pub struct CheckedFlat { path: FlatPath, figures: FlatFigures }
impl CheckedFlat {
    pub fn new(path: FlatPath) -> Result<Self, Error>; // validate_flat
    pub fn path(&self) -> &FlatPath;
    pub fn figures(&self) -> &FlatFigures;
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CheckedPlaced { placed: Placed, bounds: PlacedBounds, key: FigureKey }
impl CheckedPlaced {
    pub fn new(f: &FlatFigures, p: Placed) -> Result<Self, Error>; // validate_placed
    pub fn placed(&self) -> Placed;
    pub fn bounds(&self) -> PlacedBounds;
    /// Whether `f` has the fields `validate_placed` read.
    pub fn fits(&self, f: &FlatFigures) -> bool;
}
// The fields of FlatFigures validate_placed reads (flat.rs 877-955):
// segments, q_max, stored_box, lx, ly. Private.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FigureKey { segments: u32, q_max: [u32; 2], stored_box: [i32; 4], lx: u64, ly: u64 }

// spinext-core flat_renderer.rs, FlatRenderer gains (defaults shown):
fn upload_checked(&mut self, flat: &CheckedFlat) -> Result<FlatId, Error> {
    self.upload_flat(flat.path())
}
fn rasterize_checked_all(&mut self, fills: &[(FlatId, CheckedPlaced)])
    -> Result<Vec<RasterId>, Error>
{
    let v: Vec<(FlatId, Placed)> = fills.iter().map(|(i, c)| (*i, c.placed())).collect();
    self.rasterize_placed_all(&v)
}
// spinext-retain: Flats::request_flat_checked(path, make: FnOnce(f64)
// -> Result<CheckedFlat, E>); pending uploads hold CheckedFlat;
// Make::PlacedChecked(FlatRef, CheckedPlaced); commit_flat calls the
// two new methods. The existing methods and variants stay.
```

`metal`'s `upload_checked` stores the witness's figures and copies its
points; `rasterize_checked_all` looks up each record (as today), refuses
the batch with `Error::PlacedOutOfRange` when `fits` is false, and
otherwise uses the witness's bounds. Since `validate_placed` reads only
the key's fields [R, `core/flat.rs` 877-955: `segments`, `rows_fit` on
`q_max`, `stored_box`, and `piece_bound`/`item_bound` on `lx`, `ly`,
`segments`], equal fields and the same `Placed` give the bounds a
second call would give [I].

**Why the comparison stays.** `FlatFigures` has public fields, so
`CheckedPlaced::new` can be called on figures that no path has; the
comparison binds the witness to the figures the renderer computed for
the very points it holds. Without it a placement checked against a
larger Q could reach the transform.

**The kernels' rules with one pass** [R, design/017 "Kernels" and
`g3-stage.md` "Loop audit"; `flat.metal` 95-180]:

- `flat_transform`: threads Σ n (CPU's total), returning past it; the
  row search at most 32 steps over `p.rows`, its result clamped to rows
  − 1; l clamped to the row's n − 1; the subpath search at most 32 steps
  over the row's subpaths, clamped to subpaths − 1; every arena read
  clamped to the arena's used words − 1; the output index to slots − 1.
- The flat scan: its length min(`RC_FLAT_LEN`, cap), both the CPU's n;
  `flat_expand`: n = min(kernel total, I), threads past n return, the
  segment search at most 32 steps clamped to segments − 1; the chain's
  key writes skipped at or past `pieces_cap`, `batch_heads` at min(keys,
  cap), overflow reported.
- Every count, base, cap and bound in those clamps is the renderer's:
  n, subpaths and words from the record's figures, which `validate_flat`
  computed from the points the arena holds (`upload_checked` takes both
  from one witness); P, I and the corner box from a `CheckedPlaced`
  that `fits` the record; bases and slots from the renderer's layout.
  These clamps make every read and write in bounds whatever the data
  [R, the audit]. What validation alone guarantees is arithmetic: the
  `long` products stay below 2^63 because every stored |q| ≤ Q
  (`validate_flat`) and each row's |A|·Q + |C| + 2^38 < 2^63 (`rows_fit`
  in `validate_placed`) [R, `core/flat.rs` 846-856; design/017 "Byte
  equality"]. With one pass both facts hold for every row, since the
  arena's words come only from a `CheckedFlat` (copied verbatim by
  growth and compaction, `metal/flat.rs` 383-408, 591-600) and A, C only
  from a `CheckedPlaced` that `fits`. No other value reaches a buffer a
  flat kernel reads: prepared fills keep `validate_prepared_fill`
  (`layer.rs` 474-482), and the over-capacity fallback keeps its check
  (`renderer.rs` 3461-3465).

Options not picked: **leave** (1.8 ms of every zoom frame); **a
checked hash** of the figures in the `Placed` (a 64-bit hash of
the same nine words costs about what comparing them costs, and a
collision would admit an unchecked placement).

### 4. GPU work that starts when the CPU's ends

**Conclusion: leave it; it belongs in its own design (OQ-43).** In the
bench each frame is build, `render_in_place`, `wait`, release [R,
`bench_blocks.rs` 490-505], and the frame's command buffer, with its
rasterize chains, is committed in the render call; the GPU started 22.7
ms into the Paris zoom frame and the frame ended 0.78 ms after the GPU
[M, `second-loop-profile-2.md` "CPU and GPU in this block"].

design/007 fixes: one command buffer per frame and no wait inside one
(rule 1); rasterize deferred and batched into the next frame's command
buffer (D-29 Q2); chains fixed in count per D-84 [R, design/007
"Rules every stage obeys", "Rasterize"]. design/014 gives the flush two
staging sets, waited on only when both are busy [R, design/014 "The
second staging set"]. Committing chains while later fills are still
prepared means several command buffers a frame, each flush taking a
staging set: it amends rule 1 and the staging rule, approved designs, so
it is a design of its own. What it could gain is bounded by the
rasterize chains' share of the 11.8 ms `gpu_cb_plain` [M, pf3], which no
run has separated [M, `second-loop-profile.md` "Side questions"]. A
renderer that does not wait for each frame (the window's case) already
overlaps a frame's GPU with the next frame's CPU [I].

### 5. How the crossing is measured

**Conclusion: one block per frame kind (pick): `crossing-in` and
`crossing-out` (cold) at step h0, `crossing-back-in` and
`crossing-back-out` (reversals) at h1; each sample draws set-up frames
then one timed frame. The `crossing` block stays as it is.**

- **Kinds** (`SecondKind` gains four variants, names as given; the
  existing `Crossing` unchanged): with views A (home) and B
  (`crossing_views`):

| Block | Set-up frames (untimed) | Timed |
|---|---|---|
| `crossing-in` | `Stage::clear`, A | B, cold |
| `crossing-out` | `Stage::clear`, B | A, cold |
| `crossing-back-in` | B, A | B: B's level kept |
| `crossing-back-out` | A, B | A: A's level kept |

- With levels kept 1 a back block equals its cold block without the
  clear [I]; with 2 its timed frame uploads nothing.
- **Rows**: `bench_time`'s four (`frame_wall`, `frame_cpu`,
  `prepare_wall`, `gpu_cb_plain`), for the timed frame only, from a
  sibling `bench_time_setup` in `bench_second.rs`; `bench_time` and its
  signature are unchanged. Set-up frames are built, rendered, waited
  and released before the timed frame's clock starts.
- **Items**: the `crossing` block's, plus the timed frame's
  `SecondBuilt` counts with suffix `_T` (`second_items`, unchanged);
  `SecondBuilt` gains no field (a unit test builds it by a struct
  literal, `bench_second.rs` 205-214).
- **Check before timing**: as today (A, B, A against the reference
  stage), both stages with the block's levels kept.
- **Changed existing files**: `workloads/bench.rs` (`SecondKind`),
  `workloads/bench_second.rs`. No existing test is edited:
  `tests/bench_second.rs` names `Crossing` only and matches no kind
  exhaustively [R, `tests/bench_second.rs` 27-50]. No protected file.

Option not picked: **rows per kind in one block** (`frame_wall_in`,
`frame_wall_out` on alternate samples): whether the harness's summary
and `compare` accept a row present in half the samples is not known,
and a block mixing kinds keeps one warm-up and one probe cadence over
two costs.

## Steps

**Conclusion: five steps, each but h4 with its test step by a different agent
first (h0-t to h3-t), built on a branch off `spinext` and merged
only after the owner approves this design (D-83 item 3); each
timed by `compare A B --runs 16 --blocks bench,bench-second` against
the commit before; a step is reverted only if a slower verdict repeats
(D-66). h3 exists only if Q2 is (a).**

| Step | Builds | Must pass |
|---|---|---|
| h0 | the four blocks' kinds and `bench_time_setup` (back blocks run with levels kept 1) | names, views, set-up sequence on `cpu` (timed `paths_uploaded_T` = fills in view for cold kinds); existing tests unchanged |
| h1 | levels kept, the preference rule, `set_levels_kept`, `flat_held`; per-level flat maps; `flat_segments` per level as an append-only vector (section 2 (d)); `Stage::set_levels_kept`; window and `bench-second` set 2 | new `flat_layer_kept.rs`: the rule's cases, a swap retiring nothing, a third level retiring the kept one by its tag, the vector equal to a tree on seeded sequences; new `demo_second_kept.rs`: levels and counts with 2, `cpu` = `simd` byte for byte, `paths_uploaded_T` 0 on back blocks; existing tests unchanged |
| h2 | `CheckedFlat`, `CheckedPlaced`, the trait's two methods, `metal`'s overrides, the layer's checked paths, the demo using them | new `flat_checked.rs` (core): constructors equal the validators, values and errors; `fits` false for each field changed; testkit shared case on all three renderers: checked = unchecked rasters and ids; a mismatched witness refused, nothing retained; existing tests unchanged |
| h3 | (only if Q2 (a)) the demo's two loops, `std::thread::scope`, the threshold | `demo_second_threads.rs`: frames, `FlatId` sequences and `SecondBuilt` equal at 1, 2 and all threads on `cpu` and `simd`; `gpu_demo_second_threads.rs` (`SPINEXT_REQUIRE_METAL=1`) on `metal` |
| h4 | report: per-kind table, the cold frame profiled once (unjudged) | |

(The merge of `flat_segments` into h1 keeps it per level; D-19 lets
h1's builder add equality unit tests of its own for it.)

**Expected per block** [I; Paris 1280 × 800 unless named; bases [M] from
`second-loop-speedups.md` after q5b]:

| Step | Block | Expected | Shown false by |
|---|---|---|---|
| h0 | `crossing-out`, `-in` | 85.5 and 56.1 ms, as the split; Tiger about 6.0 (in) and 3.3 (out) [I: section 1's attribution] | either median more than 5% from its split figure in the same run (set-up frames perturb the timed one) |
| h0 | every existing block | unchanged | any verdict, repeated |
| h1 | `crossing-back-out` | about 40 ms (frame A's rows without flatten, upload, validation and inserts: 24.3 CPU + 16.2 GPU, pf3) | above 50 ms, or `paths_uploaded_T` > 0 |
| h1 | `crossing-back-in` | about 30 to 38 ms (B's 40.5 CPU less about 21 of per-path work scaled by paths and segments) | above 45 ms |
| h1 | Tiger back blocks | near its zoom frame, 1.9 to 2.7 ms | above 3.5 ms |
| h1 | cold blocks | −4 to −6.6 ms out, −2 to −2.7 in (the inserts, by path count) | `crossing-out` not established faster by 3 ms; q4 showed a share can be absent |
| h1 | zoom, rotate, fracpan, moves; `bench:` | unchanged | a slower verdict, repeated (D-66) |
| h2 | zoom, rotate, fracpan | −1.0 to −1.8 ms (1.76 less the comparison) | not established faster, or by under 0.5 ms |
| h2 | `crossing-out`, `-in` | −3.0 to −4.9, −1.3 to −2.0 | not established faster |
| h2 | Tiger, `bench:` | no measurable change (182 fills; first preparation untouched) | a slower verdict, repeated |
| h3 | `crossing-out` | −11 to −14 ms at 2 to 3 threads: (20.5 + 3.2)·(1 − 1/s), s 1.86 to 2.55 as fp1 measured on Line [M, `flattener-profile.md` "Threads"] | `frame_cpu` of the timed frame not falling by half of 23.7 ms; any byte or id difference across thread counts (a defect, not a timing) |
| h3 | `crossing-in` | −5 to −8 ms | as above, by half of about 13 ms |
| h3 | steady blocks | unchanged: no miss, no thread | a slower verdict, repeated |

With h1 to h3, Paris's cold crossing out is expected near 85.5 − 6 −
4 − 12 ≈ 60 to 70 ms (0.9 to 1.05 times the first preparation's zoom
frame), and a reversal near 40 ms [I, sums of the rows above].

## Portability notes

The level rule with a kept level, the vector and the witnesses are in
`spinext-retain` and `spinext-core` (`no_std`, no `unsafe`), pure logic
that a Fuchsia port keeps. Threads stay the embedder's (D-40), as a
Flatland client's session work would be. Nothing crosses Shapeland's
renderer abstraction; Forma stays a drop-in, untouched (OQ-23).

## Testing plan

Tests first, by a different agent (D-19, design/003), all in new files;
no existing test or protected file is edited (`PROGRESS.md` "What
needs Josh"). By hand: the rule at each band's ends (norm = ℓ', norm
= ℓ'/4, both kept levels fitting, the current preferred). Equalities:
witness paths against unchecked paths on every renderer; thread counts
1, 2, all. Mutations (each run and restored): the preference dropped;
a swap retiring the kept level; the third level retiring the current;
`fits` ignoring `lx`; `upload_checked` storing figures recomputed from
another path; results joined out of order; the threshold
inverted. No kernel changes, so no kernel runs with a clamp altered.

## Alternatives considered

Section 2's (c), section 3's leave and hash, section 5's rows per kind;
retiring the old level only when memory exceeds a budget (no budget
exists in the layer, design/015 "The policy"); a level kept per path
(the map would hold paths of many levels, unbounded under a long
zoom).

## Open questions introduced

**OQ-43 — Overlapping a frame's CPU work with its GPU work.** Committing
rasterize chains while later fills are prepared, or pipelining frames
in the demo and bench; amends design/007 rule 1 and design/014's
staging sets. Not measured: the chains' share of a frame's GPU time.

## Questions for the owner

**Q1. The crossing.** (a) Kept level, then threads (pick, threads per
Q2); (b) kept level only; (c) (a) plus flattening ahead.

**Q2. Threads (amends D-57).** (a) The demo lends scoped threads for a
frame's misses above a threshold; Spinext's crates gain none (pick);
(b) no threads: D-57 stands, cold crossings keep `flatten` on the
render thread; (c) a pool inside `spinext-retain` (against D-40).

**Q3. Levels kept.** (a) A layer setting, default 1, set to 2 by the
window and `bench-second`; no existing test edited (pick); (b) default
2, with `level_change_retires_flats` (`flat_layer.rs` 476),
`second_layer_across_levels` and `second_frames_over_levels`
(`demo_second.rs`) edited by a test agent, listed.

**Q4. Validation.** (a) Witness types (pick); (b) leave; (c) a checked
hash.

**Q5. Measurement.** (a) A block per kind with set-up frames (pick);
(b) rows per kind in the `crossing` block.

**Q6. CPU and GPU overlap.** (a) Its own design, OQ-43 (pick); (b) in
this one.

## What approval covers

This design with its picks, the names and signatures above, steps
h0-t to h4 (h3 only with Q2 (a)), built on a branch off `spinext`
and merged only after the owner approves it (D-83
item 3). It amends design/017 in: the level rule (with levels kept 2
only), the layer's held flats per level, `FlatRenderer`'s two added
methods with defaults, and the demo's frame loop (h3). It edits no
existing test and no protected file, changes no rule of `SPEC.md` or
`COUNTERS.md`, adds no field to a type an existing test builds by a
literal (`SecondBuilt`, `Committed`, `CommittedFlats`, `FlatRef` and
`Make` keep theirs; `Make` gains a variant, matched only in
`layer.rs`) [I: no exhaustive match on `Make` outside `layer.rs` was
found; the test steps confirm it].

## Not known

- Where `upload_flat`'s 10.8 ms goes: q5 removed its word vectors with
  no gain [M]; h4 profiles the cold frame once.
- Whether the harness accepts rows present in half a block's samples
  (section 5's option (b)).
- Whether set-up frames change the timed frame's GPU state enough to
  differ from the split figures (h0's check).
- Paris 2048²'s crossing frames after q1 to q5b; Tiger's per-frame
  profile.
- Whether scoped threads inherit the measuring thread's QoS, and how
  D-40's deadline would reach them.
- How many lent threads the demo should take (OQ-31: not every core).
- The rasterize chains' share of `gpu_cb_plain` (OQ-43).
