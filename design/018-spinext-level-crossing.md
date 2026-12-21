# 018 — The level crossing under the second preparation, and the costs taken with it
Status: Approved (2026-12-21)
Answers: none; amends design/017 (Approved) in its layer's level rule,
`FlatRenderer` and the demo; raises OQ-43.

## Summary

**A frame that changes the layer's level costs 1.3 to 2.3 times the
first preparation's zoom frame because it flattens, validates twice and
uploads every path in view; nothing of it overlaps. This design (1)
splits the crossing into one block per frame kind, so that crossings
can be judged; (2) keeps the level left behind until a third level
replaces it, with hysteresis on returning to it, so that a zoom that
returns finds its paths; (3) validates each path and each placement
once, the renderer accepting a witness only a validation constructs;
(4) if the owner amends D-57, flattens a frame's misses on at most two
threads the demo lends. Flattening ahead of a crossing and a vector for
the layer's segment counts are not built; overlapping CPU and GPU work
inside a frame goes to its own design (OQ-43).**

Expected [I, "Steps"], Paris 1280 × 800: a returning crossing from
85.5 ms to about 40 ms; a crossing to a level not held from 85.5 to
about 81 to 83 ms without threads and about 67 to 77 ms with them; the
zoom frame from 33.2 to about 31.5 to 32 ms.

## Terms

design/017's terms (level, flat fill, arena, figures, `FlatId`, flat
map, `Placed`, P, I, corner box) are used as defined there. Added:

- **Crossing frame**: a frame whose `begin_frame` returns a level other
  than the current one. **Cold crossing**: one to a level whose flats
  the layer does not hold. **Reversal**: one to a level it holds.
- **Kept level**: the level left behind at the last level change, whose
  flats stay held; **levels kept** (1 or 2) is a layer setting, 1 being
  design/017's behaviour. **Fresh level** f: the smallest power of two
  at least the frame's norm (design/017's choice on a change).
- **Witness**: a value whose fields are private to `spinext-core` and
  which only a validation constructs: `CheckedFlat` (a `FlatPath` and
  its figures) and `CheckedPlaced` (a `Placed`, its `PlacedBounds` and
  the figure fields `validate_placed` reads).
- **Set-up frames**: untimed frames drawn before each timed frame, so
  that every timed frame of a block is of one kind.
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
  crossing_split.py` 1-12], reading the samples files of the run
  directories `g7-bench-second` and `q1-bench` to `q5b-bench` (not
  committed; their SHA-256 in each `compare.tsv`). After q5b: Paris
  1280 × 800 56.1 and 85.5 ms, Tiger 1280 × 800 about 3.3 and 6.0 ms
  [M, `second-loop-speedups.md` q5]. Paris 2048² was not split after
  g7 (70.4 and 113.0 ms at g7 [M, `gpu-transform-g7.md`]).
- A continuous zoom crosses once per doubling of ‖L‖_F inward and once
  per factor of four outward [R, `layer.rs` 378-391, design/017
  "Levels in the layer"].
- **Estimates that failed**: pf3's 4.6 ms for the flat map's tree
  search; q4's hash maps for it and `flat_segments` made the zoom frame
  14% slower and moved the crossing frames about 1 ms (84,999 and 56,641
  to 84,211 and 55,144 µs); q5's direct arena write gained nothing on
  the 10.8 ms `upload_flat` row [M, `second-loop-speedups.md` q4, q5].
  Every gain below is [I] with what would show it false.

## Goals / Non-goals

Goals: a crossing block per frame kind with usable verdicts; returning
crossings at about the cost of the steady frame, with no level flipping
on a wobbling norm; cold crossings shorter; one validation of each path
and placement with the kernels' safety rules intact; bytes unchanged
for a given level sequence (R46); no test from before this design
edited.

Non-goals ("What stays out"): placement reuse (OQ-42); anything about
the first preparation; flattening on the GPU; the tighter bound P'
(D-85 Q4); hash maps in the layer (q4); overlapping a frame's CPU and
GPU work (OQ-43); fast variants (D-55); a frame deadline for lent
threads (Q2).

## Design

### 1. Where the crossing frame's time goes

**Conclusion: of the dearer Paris crossing frame's 68.6 ms of CPU, about
44 ms is per-path work a steady frame does not do: `flatten` 20.5,
`upload_flat` 10.8, `validate_flat` twice 6.3, the layer's
`flat_segments` inserts 6.6 [M shares, `second-loop-profile-2.md` "The
crossing's dearer frame"], the last in doubt since q4. The rest is a
zoom frame's work. CPU and GPU add.**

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

The dearer frame is the one back to A on Paris (all 50,620 paths) and,
on Tiger, B (127,930 placed segments against 69,751) [I, `runs.tsv`
items; not separated by a profile].

### 2. The crossing: which options, combined how

**Conclusion: keep the level left behind (levels kept 2) with a
hysteresis rule for returning to it, built first; then, if the owner
amends D-57, flatten misses on lent threads; flattening ahead is not
built. The kept level removes all per-path work from a reversal;
threads shorten a cold crossing; neither makes a cold crossing free.**

#### (a) Keep the level left behind (pick, first)

- **Rule.** `begin_frame(max_norm)` with current level ℓ, kept level ℓ'
  and fresh level f: if ℓ fits (max_norm ≤ ℓ and max_norm > ℓ/4), ℓ;
  else if ℓ' fits and either ℓ' = f or ℓ' is 2ℓ or ℓ/2, ℓ'; else f, as
  today [R, `layer.rs` 378-391]. At a successful commit that changes
  the level: to ℓ', the two swap and nothing is retired; to a new level,
  the kept level's flats are retired (tagged with the issued value,
  released by `release_due_flat` as today) and ℓ becomes kept. With
  levels kept 1 there is never a kept level, so the rule and every
  count are today's.
- **Why the two conditions.** A held level that fits serves within the
  band design/017 accepts for the current level (up to twice the
  segments) [R, design/017 "Levels in the layer"], so every frame stays
  inside its error bound. Taking ℓ' only when it is the fresh level or
  a neighbour of ℓ stops a pair four times apart from flipping: their
  bands, (b/4, b] and (b, 4b], touch, and from norms 6, 1.9, 2.1, 1.9,
  2.1, ... a rule taking any fitting ℓ' gives 8, 2, 8, 2, ... [I, the
  rule]. Under this rule: 8; 2 (cold, kept 8); 4 (cold: 8 is neither f
  = 4 nor a neighbour of 2; 8 retired, kept 2); then 4 for good, as
  today's rule gives. Its mirror 0.6, 2.1, 1.9, 2.1, ... gives 1, 4
  (cold, kept 1), then 4. Two levels 2× apart swap as a reversal: from
  ℓ = 4 with ℓ' = 2, a norm of 0.9 returns to 2 (a neighbour), and the
  next swap back needs a norm above 2, a factor of more than 2 later.
  The bench's pair, 2 and 8, swaps because ℓ' = f each way (1.065 gives
  f = 2; 4.26 gives f = 8).
- **Worst case** [I, the rule over powers of two]: a norm that wobbles
  across any band's edge while staying within a factor of 2 changes the
  level at most twice (a reversal or cold crossing, then a cold crossing
  to a level whose band holds the whole wobble) and then never; a norm
  alternating between values more than 4 apart changes the level every
  frame under any rule, today's included, and here every change after
  the first two is a reversal.
- **What is held.** Between frames, two levels: arena bytes [M, g7
  `runs.tsv` `flat_bytes_held_A`, `_B`] Paris 10.63 + 6.01 = 16.6 MB
  (1280 × 800) and 11.99 + 4.73 = 16.7 MB (2048²); Tiger 1.58 and 2.10
  MB. **The peak is three levels**: `commit_flat` uploads the new level
  (`layer.rs` 482-492) before `finish` retires the kept one (540,
  343-354); released words stay holes until the next flush compacts
  (`metal/flat.rs` 374-377; `renderer.rs` 1661-1662); capacity doubles
  (`metal/flat.rs` 313-319) and never shrinks (591-597) [R]. On Paris
  1280 × 800 a third level as large as A's gives 27.3 MB live, a
  capacity of 2^23 words (32 MiB) [I], against 16.6 MB with one level
  kept. Bookkeeping, about 0.3 KB a flat [I, `core/flat.rs` 610-641;
  not measured], is about 15 MB for a kept level of A's 50,620 flats.
- **When released**: when a level neither current nor kept becomes
  current; and by `set_levels_kept(1)` (below).
- **What a reversal gains**: flatten, both validations, upload and the
  per-flat inserts; it still misses every raster (keys carry L and the
  level, `frame.rs` 1041-1050) and places every fill, so it costs about
  a zoom frame at that view [I].
- **The layer.** `flats` becomes one map per held level (current, kept);
  `request_flat` searches the frame level's map. `flats_held` and
  `flat_bytes_held` count both levels. `take_all_flats` returns the
  current level's flats, then the kept level's (each in its map's
  order), then the retirees (in retirement order). New:
  `Layer::set_levels_kept(&mut self, n: u8)`, n 1 or 2 (panics
  otherwise, and inside a frame), called between frames: going to 1
  while a kept level is held retires its flats with the issued value,
  counted by the next `release_due_flat`; going to 2 with nothing kept
  changes nothing held. `levels_kept(&self) -> u8`. Default 1. It is a
  setting, not held state: `forget_all` and `take_all_flats` drop or
  return both levels' flats and leave it as set.
- **The demo.** `Stage::set_levels_kept(&mut self, n: u8)` (panics as
  the layer's does) records n and sets it on the stage's layer, and on
  the layer of every renderer the stage switches to; `Stage::levels_kept(&self)
  -> u8`. Under the first preparation it changes nothing drawn. Only the
  window's render thread and the new returning blocks (section 5) set
  2; every other stage keeps 1. **The existing `crossing` block stays at
  levels kept 1**: its frames, items and values are design/017's (every
  frame changes the level, `bench_second.rs` 12-14). With 1,
  `second_layer_across_levels`, `second_frames_over_levels`
  (`demo_second.rs`) and `level_change_retires_flats` (`flat_layer.rs`
  476) hold unedited; with 2 the first two would fail (levels 2, 8, 16,
  16, **8**, 1 against the test's 4 at the fifth frame, and
  `flats_released` counts) [I, the rule on the test's norms] (Q3).
- **Bytes.** The level is an input; both stages of a `bench-second`
  check set the same levels kept [R, `bench_second.rs` 17-22].

#### (b) Flatten on lent threads (pick, after (a), only with Q2's amendment)

- **D-57** picked "no flattening threads"; design/012 "Threads for
  flattening" fixed the shape if a frame kind later shows flattening as
  its long pole: the layer runs its pure functions on threads the
  embedder lends, with the per-frame deadline passed through (D-40), in
  contiguous ranges whose outputs are concatenated in order [R]. The
  cold crossing is that frame kind: `flatten` is 20.5 of its 68.6 ms of
  CPU [M, pf3]. OQ-31 allows "one or two extra threads" [R].
- **What the crates allow today.** `flatten` and `validate_flat` are
  pure, in `no_std` core [R, `core/flat.rs` 238, 676]; `FlatPath` holds
  `Vec`s and plain fields, so it is `Send` [I, auto traits];
  `MetalRenderer` is not `Send` [R, `renderer.rs` 845-846]; the layer
  calls `make` inside `request_flat`, inside the frame's request loop
  [R, `layer.rs` 79-99; `frame.rs` 1056-1061], so today nothing runs
  ahead of the loop.
- **Shape (departs from design/012's: the demo runs the threads, the
  layer gains none).** The demo's full pass becomes two loops. The
  first runs each instance's decision once (cull, clip, key; it alone
  updates `culled` and the box map, `frame.rs` 978-1050) and records it;
  it collects the distinct paths of unclipped fills that the layer does
  not hold at the frame's level (new read-only `Layer::flat_held(&self,
  path) -> bool`, built at h3: between `begin_frame` and the frame's
  commit, whether the frame level's map holds the path or this frame
  has a pending upload of it; false outside a frame). If they number at least 256 [I: fp1
  found thread start-up equal to the work below about 0.1 ms], they are
  cut into contiguous ranges, run on at most two `std::thread::scope`
  threads plus the render thread, each computing
  `CheckedFlat::new(flatten(..))` (section 3); each worker sets
  user-interactive QoS first, as fp1's did [R, `flattener-profile.md`
  127-129]. Results are kept in a vector indexed like the path list,
  with a map from path to index. The second loop requests from the
  recorded decisions (it alone updates `refused`); `make` for a path
  takes its result out of the vector; a later instance of a path whose
  result was taken finds the path's pending upload (no `make` call), and
  if that first result was an error, its `make` flattens on the render
  thread, as today [R, design/017 "Not known"]. Uploads keep request
  order, so `FlatId`s, tables and bytes are those of one thread [I]; a
  test pins it (R46, R47 item 10).
- **The deadline is deferred** (Q2): no frame of the bench or window
  passes one through today, and the threads join inside the frame.
- **Not in Spinext's crates**: `spinext-retain` and `spinext-core` gain
  no thread (D-40).

#### (c) Flatten ahead of the crossing (not built)

Outward the next level and the paths coming into view are hard to
predict [M, B culls 30,028 of 50,620 Paris fills]; on the render thread
it moves the cost into earlier frames (44 ms over ten frames adds 4.4
ms to each [I]) and a wrong guess wastes CPU and a level's memory; on
lent threads it is (b) started earlier, which (b) can grow into.

#### (d) The segment counts in a vector (not built)

`flat_segments` (`BTreeMap<FlatId, u32>`, `layer.rs` 193) is written at
every upload (358) and read only when a closure returns a `FlatRef`
other than the last given (429) [R]. An append-only vector would hold
the same pairs. Not built: q4 put this tree and the flat map in hash
maps and the crossing frames moved by about 1 ms [M, "Context"], not
the 6.6 ms share. h4's profile of the cold frame decides whether it is
proposed later.

#### Order

(a), then section 3's single validation, then (b) if Q2 allows: (a) is
the largest and surest gain on its kind and changes one crate's policy;
(b) needs a decision and reshapes the demo's loop.

### 3. Validation done twice

**Conclusion: witness types (pick). `CheckedFlat` and `CheckedPlaced`
are constructed only by `validate_flat` and `validate_placed`; two new
trait methods take them, with default bodies that validate again, so
`cpu` and `simd` change nothing; `metal` overrides both and validates
nothing twice. The renderer still compares the witness's nine figure
fields (eleven 32-bit words) with the record's.**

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
// -> Result<CheckedFlat, E>) -> Result<(FlatRef, FlatFigures), E>, as
// request_flat returns; pending uploads hold CheckedFlat;
// Make::PlacedChecked(FlatRef, CheckedPlaced). The existing methods and
// variants stay.
```

- **`request_flat_checked`** is `request_flat` with the witness taken
  as is (no second `validate_flat`); it refuses a witness whose
  `figures().level` is not the frame's level, bit for bit, with
  `Error::InvalidFlatPath`, holding nothing, so a result computed at
  another level is never held under the wrong key.
- **`commit_flat`** uploads each pending path with `upload_checked`
  (every pending upload is a `CheckedFlat`; `request_flat` wraps its
  validated path without a second pass). Its placed misses go to the
  renderer in one batch in request order either way: to
  `rasterize_checked_all` when every placed miss of the frame is
  `Make::PlacedChecked`, else to `rasterize_placed_all` with checked
  ones unwrapped by `placed()`. So a frame of unchecked `Make::Placed`
  misses, as the existing layer tests make (`flat_layer.rs` 187-191,
  whose `UNIT` placement `validate_placed` would refuse), makes today's
  one call. A frame with no placed miss makes the call it makes today.
- **`metal`**: `upload_checked` stores the witness's figures and copies
  its points; `rasterize_checked_all` looks up each record (as today),
  refuses the batch with `Error::PlacedOutOfRange` when `fits` is false,
  retaining nothing, and otherwise uses the witness's bounds. Since
  `validate_placed` reads only the key's fields [R, `core/flat.rs`
  877-955: `segments`, `rows_fit` on `q_max`, `stored_box`, and
  `piece_bound`/`item_bound` on `lx`, `ly`, `segments`], equal fields
  and the same `Placed` give the bounds a second call would give [I].
  `cpu` and `simd` keep the default bodies, which validate each
  placement against the record they hold, so a witness that does not
  `fit` is refused by them only when that validation refuses it.

**Why the comparison stays.** `FlatFigures` has public fields, so
`CheckedPlaced::new` can be called on figures that no path has; the
comparison binds the witness to the figures the renderer computed for
the very points it holds. Without it a placement checked against a
larger Q could reach the transform.

**The kernels' rules with one pass** [R, design/017 "Kernels" and
`g3-stage.md` "Loop audit"; `flat.metal` 95-180]:

- Every loop is a search of at most 32 steps or a dispatch of a CPU
  total; every index is clamped to a CPU-written count (rows, the row's
  n and subpaths, the arena's used words, slots, I, `pieces_cap`), as
  the audit lists [R].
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
  from a `CheckedPlaced` that `fits`, or from `rasterize_placed_all`,
  which validates. No other value reaches a buffer a flat kernel reads:
  prepared fills keep `validate_prepared_fill` (`layer.rs` 474-482), and
  the over-capacity fallback keeps its check (`renderer.rs` 3461-3465).

Options not picked: **leave** (1.8 ms of every zoom frame); **a
checked hash** of the figures in the `Placed` (a 64-bit hash of the
same eleven words costs about what comparing them costs, and a
collision would admit an unchecked placement).

### 4. GPU work that starts when the CPU's ends

**Conclusion: leave it; it belongs in its own design (OQ-43).** In the
bench each frame is build, `render_in_place`, `wait`, release [R,
`bench_blocks.rs` 490-505], and the frame's command buffer, with its
rasterize chains, is committed in the render call; the GPU started 22.7
ms into the Paris zoom frame and the frame ended 0.78 ms after the GPU
[M, `second-loop-profile-2.md` "CPU and GPU in this block"].

design/007 fixes one command buffer per frame and no wait inside one
(rule 1), with rasterize deferred into the next frame's command buffer
(D-29 Q2); design/014 gives the flush two staging sets [R, design/007
"Rules every stage obeys", design/014 "The second staging set"].
Committing chains while later fills are prepared means several command
buffers a frame, each taking a staging set: an amendment of approved
designs, so a design of its own. Its gain is bounded by the chains'
share of the 11.8 ms `gpu_cb_plain` [M, pf3], which no run has
separated [M, `second-loop-profile.md` "Side questions"].

### 5. How the crossing is measured

**Conclusion: one block per frame kind (pick): `crossing-in` and
`crossing-out` (cold, levels kept 1) and `crossing-back-in` and
`crossing-back-out` (returning, levels kept 2 from h1); set-up frames
run in the harness's `Frames::setup`, outside the timed span. The
`crossing` block stays as it is, at levels kept 1.**

- **Kinds** (`SecondKind` gains four variants, names as given; the
  existing `Crossing` unchanged), with views A (home) and B
  (`crossing_views`):

| Block | Set-up frames | Timed | Levels kept |
|---|---|---|---|
| `crossing-in` | `Stage::clear`, A | B, cold | 1 |
| `crossing-out` | `Stage::clear`, B | A, cold | 1 |
| `crossing-back-in` | B, A | B: B's level kept | 1 at h0, 2 from h1 |
| `crossing-back-out` | A, B | A: A's level kept | 1 at h0, 2 from h1 |

- With levels kept 1 a back block equals its cold block without the
  clear [I]; with 2 its timed frame uploads nothing. The cold blocks
  stay at 1 because there the timed frame retires the level it leaves,
  as a cold crossing with two levels held retires the kept one.
- **One set-up sequence, every renderer**, in a new public module
  `workloads/crossing.rs` (macOS):

```rust
/// The kind's set-up frames drawn on `stage` (`Stage::clear` first for
/// the cold kinds), each built, rendered and its stale rasters
/// released: on `metal` as `bench_blocks::draw` does (in place, waited
/// for), on `cpu` and `simd` by `Stage::draw_into` into a scratch
/// target. On `metal` the renderer's render times are taken and
/// dropped before it returns, so none is left for a later frame's
/// rows. An error for a kind that is not one of the four.
pub fn crossing_setup(stage: &mut Stage, scene: &DemoScene, kind: SecondKind,
    views: &[View; 2], size: SurfaceSize, tile: TileSize) -> Result<(), String>;
/// The view a kind times: B for the `-in` kinds, A for the `-out`
/// kinds; `None` for a kind that is not one of the four.
pub fn crossing_timed(kind: SecondKind, views: &[View; 2]) -> Option<View>;
/// `crossing_setup`, then the timed view drawn the same way: what that
/// frame's build did.
pub fn crossing_rehearsal(stage: &mut Stage, scene: &DemoScene, kind: SecondKind,
    views: &[View; 2], size: SurfaceSize, tile: TileSize) -> Result<SecondBuilt, String>;
// workloads/bench.rs, beside `kinds_of`: the group's kinds for a scene
// in block order (the scene's bench kinds, `Crossing`, then the four).
pub fn second_kinds_of(scene: &str) -> Vec<SecondKind>;
```

  `Stage::draw_into` refuses a `metal` stage (`demo/frame.rs`
  1513-1515) and `bench_blocks::draw` takes only one (75-104) [R],
  hence the two ways; the reference stage of a check draws with
  `draw_into` and the `metal` stage with `draw` today
  (`bench_second.rs` 94-101) [R].
- **Rows**: `SetupFrames`, a `Frames` implementation in
  `bench_second.rs`: `setup` is `crossing_setup`; `frame` is
  `bench_time`'s frame body (`bench_blocks.rs` 490-523) with the view
  `crossing_timed` gives. `Host::observe` times `frame` alone and calls
  `setup` before every warm-up and timed frame [R, `host.rs` 55-60,
  247-268, 495-512]. Rows as `bench_time`'s: `frame_wall`, `frame_cpu`,
  `prepare_wall`, `gpu_cb_plain`. `bench_time`'s behaviour is unchanged.
- **Items**: the `crossing` block's, plus `_T` items: in
  `second_check`, after the A, B, A pixel check, `crossing_rehearsal`
  on the check's `metal` stage records the timed frame's `SecondBuilt`
  through `second_items("T", ..)`, before `h.block` takes the items
  [R, `host.rs` 438-446]. No harness change; `SecondBuilt` gains no
  field (a unit test builds it by a literal, `bench_second.rs`
  205-214).
- **Check before timing**: as today, both stages with the block's
  levels kept. From h1 the back blocks' check therefore runs at 2: its
  third frame (A again) is a reversal (`paths_uploaded_A2` 0, the held
  counts over both levels) and `paths_uploaded_T` is 0.
- **Changed existing files**: `workloads/bench.rs` (`SecondKind`),
  `workloads/bench_second.rs`, `workloads/mod.rs` (the new module),
  `workloads/bench_blocks.rs` (`bench_time`'s frame body as a function
  `SetupFrames` shares; `bench_time`'s behaviour unchanged),
  `workloads/host.rs` (a constructor for unit tests only). No test
  from before this design is edited: `tests/bench_second.rs` names
  `Crossing` only and matches no kind [R, `tests/bench_second.rs`
  27-50]. No protected file. One test of this design's own is amended
  at h1 by the test agent: `tests/gpu_crossing_kinds.rs` (written at
  h0, when every block ran at levels kept 1) asserts the back kinds'
  `_A2` and `_T` items equal the cold ones (332-383); from h1 it
  asserts section 5's values for the back kinds at levels kept 2 and
  keeps its assertions for the cold kinds.

Option not picked: **rows per kind in one block** (alternate samples
naming different rows): whether `compare` accepts a row present in half
the samples is not known.

## Steps

**Conclusion: h0 to h2 and h4, each built step with its test step by a
different agent first, built on a branch off `spinext` and merged
only after the owner approves this design (D-83 item 3); each
timed by `compare A B --runs 16 --blocks bench,bench-second` against
the commit before; a step is reverted only if a slower verdict repeats
(D-66). h3 is outside that build: it waits for the owner's answer to
Q2, since D-57 stands until then.**

| Step | Builds | Must pass |
|---|---|---|
| h0 | the four kinds, `second_kinds_of`, `crossing_setup`, `crossing_timed`, `crossing_rehearsal`, `SetupFrames`, the `_T` items (all at levels kept 1) | names, order, views; `crossing_rehearsal` on `cpu`: `paths_uploaded` of the timed frame = its fills in view for every kind; on `metal` no render time left after `crossing_setup`, the same counts as `cpu`; existing tests unchanged |
| h1 | levels kept, the rule, `set_levels_kept`, `levels_kept`; per-level flat maps; `Stage::set_levels_kept`; the window and the back blocks set 2 | new `flat_layer_kept.rs`: the rule at each band's ends; the sequences 6, 1.9, 2.1, 1.9, 2.1 (levels 8, 2, 4, 4, 4) and 0.6, 2.1, 1.9, 2.1 (1, 4, 4, 4); a 2×-apart swap and its return; a swap retiring nothing; a third level retiring the kept one by its tag; `set_levels_kept(1)` with a kept level retiring it, counted by the next `release_due_flat`; `set_levels_kept(2)` with none kept changing nothing; `take_all_flats`' order; new `demo_second_kept.rs`: levels and counts with 2, `cpu` = `simd` byte for byte, the back kinds' timed frame uploading nothing; the `crossing` block's items as at g7; existing tests unchanged |
| h2 | `CheckedFlat`, `CheckedPlaced`, the two trait methods, `metal`'s overrides, `request_flat_checked`, `Make::PlacedChecked`, `commit_flat`'s two batches, the demo using them | new `flat_checked.rs` (core): constructors equal the validators, values and errors; `fits` false for each field changed; layer: an all-checked frame makes one `rasterize_checked_all`, a mixed frame one `rasterize_placed_all` in request order; a witness at another level refused, nothing held; testkit shared case on all three renderers: checked = unchecked rasters and ids, a mismatched witness refused with nothing retained; existing tests unchanged |
| h3 | (after Q2 (a)) the demo's two loops, at most two scoped threads, the threshold | `demo_second_threads.rs`: frames, `FlatId` sequences and `SecondBuilt` equal at 1, 2 and 3 threads on `cpu` and `simd`, with an instance repeating a path whose flattening fails; `gpu_demo_second_threads.rs` (`SPINEXT_REQUIRE_METAL=1`) on `metal` |
| h4 | report: per-kind table, the cold frame profiled once (unjudged) | |

**Expected per block** [I; Paris 1280 × 800 unless named; bases [M] from
`second-loop-speedups.md` after q5b]:

| Step | Block | Expected | Shown false by |
|---|---|---|---|
| h0 | `crossing-out`, `-in` | 85.5 and 56.1 ms, as the split; Tiger about 6.0 (in) and 3.3 (out) [I: section 1's attribution] | either median more than 5% from its split figure in the same run |
| h0 | every existing block | unchanged | any verdict, repeated |
| h1 | `crossing-back-out` | about 40 ms (frame A's rows without flatten, upload, validation and inserts: 24.3 CPU + 16.2 GPU, pf3) | above 50 ms, or `paths_uploaded_T` > 0 |
| h1 | `crossing-back-in` | about 30 to 38 ms (B's 40.5 CPU less about 21 of per-path work scaled by paths and segments, + 14.9 GPU) | above 45 ms |
| h1 | Tiger back blocks | near its zoom frame, 1.9 to 2.7 ms | above 3.5 ms |
| h1 | cold blocks, `crossing`, zoom, rotate, fracpan, moves; `bench:` | unchanged: all at levels kept 1, today's code path | a slower verdict, repeated (D-66) |
| h2 | zoom, rotate, fracpan | −1.0 to −1.8 ms (1.76 less the comparison) | not established faster, or by under 0.5 ms |
| h2 | `crossing-out`, `-in` | −3.0 to −4.9, −1.3 to −2.0 (the renderer's `validate_flat` and `validate_placed`) | not established faster |
| h2 | Tiger, `bench:` | no measurable change (182 fills; first preparation untouched) | a slower verdict, repeated |
| h3 | `crossing-out`, `frame_wall` | −6 to −14 ms: (20.5 + 3.2)·(1 − 1/s), s 1.35 to 2.55 over fp1's Glyph, Line and Paragraph at 2 and 3 threads [M, `flattener-profile.md` "Threads"] | not established faster, or by under 4 ms; any byte or id difference across thread counts (a defect, not a timing) |
| h3 | `crossing-in`, `frame_wall` | −3 to −8 ms (about 13 ms of flattening and validation, scaled by segments) | not established faster |
| h3 | steady blocks | unchanged: no miss, no thread | a slower verdict, repeated |

A CPU saving need not reach `frame_wall` one for one: q5's second item
cut 1.1 ms of the first preparation's `frame_cpu` and `gpu_cb_plain`
rose 1.1 ms [M, `second-loop-speedups.md` q5].

With h2 alone Paris's cold crossing out is expected near 85.5 − 3.0 to
4.9 ≈ 81 to 83 ms; with h3, 67 to 77 ms (1.0 to 1.15 times the first
preparation's zoom frame); a reversal near 40 ms [I, the rows above].

## Portability notes

The level rule with a kept level and the witnesses are in
`spinext-retain` and `spinext-core` (`no_std`, no `unsafe`), pure logic
that a Fuchsia port keeps. Threads stay the embedder's (D-40), as a
Flatland client's session work would be. Nothing crosses Shapeland's
renderer abstraction; Forma stays a drop-in, untouched (OQ-23).

## Testing plan

Tests first, by a different agent (design/003; D-19 for any equality
tests a builder adds), all in new files; no test from before this
design and no protected file is edited (`PROGRESS.md` "What needs
Josh"); h1's test step amends the back kinds' assertions of h0's
`gpu_crossing_kinds.rs` (section 5). Cases are listed in
"Steps". Mutations (each run and restored): each condition of the rule
dropped; a swap retiring; `set_levels_kept(1)` keeping the level;
`fits` ignoring `lx`; `request_flat_checked` ignoring the level; a
mixed frame sent to `rasterize_checked_all`; thread results joined out
of order. No kernel changes, so no kernel runs
with a clamp altered.

## Alternatives considered

Section 2's (c) and (d), section 3's leave and hash, section 5's rows
per kind; a kept level taken whenever it fits (flips on a norm wobbling
between levels four times apart); retiring by a memory budget (the layer
has none, design/015 "The policy"); converting unchecked placements in
`commit_flat` (the layer has no figures by `FlatId`, and design/017's
tests place with values `validate_placed` refuses).

## Open questions introduced

**OQ-43 — Overlapping a frame's CPU work with its GPU work.** Committing
rasterize chains while later fills are prepared, or pipelining frames
in the demo and bench; amends design/007 rule 1 and design/014's
staging sets. Not measured: the chains' share of a frame's GPU time.

## Questions for the owner

**Q1. The crossing.** (a) Kept level, then threads (pick, threads per
Q2); (b) kept level only; (c) (a) plus flattening ahead.

**Q2. Threads (amends D-57 and design/012 "Threads for flattening").**
(a) Pick: the demo, not the layer, runs a frame's flattening misses
(256 or more) on at most two scoped threads plus the render thread
(OQ-31), each at user-interactive QoS; the layer gains only
`flat_held` and the checked request; the per-frame deadline of D-40 is
deferred until a frame passes one through, and approving (a) approves
that deferral. (b) No threads: D-57 stands, cold crossings keep
`flatten` on the render thread. (c) A pool inside `spinext-retain`
(against D-40).

**Q3. Levels kept.** (a) A layer setting, default 1, set to 2 by the
window and the returning blocks; no test from before this design
edited (pick); (b)
default 2, with `level_change_retires_flats` (`flat_layer.rs` 476),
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
h0-t to h2 and h4, built on a branch off `spinext`
and merged only after the owner approves it (D-83
item 3); h3 only after the owner answers Q2 with (a). It amends
design/017 in:

- the level rule (a kept level, preferred under section 2 (a)'s
  conditions, with levels kept 2 only), held flats per level,
  `flats_held` and `flat_bytes_held` counting both levels,
  `take_all_flats`' order, and the new `set_levels_kept` and
  `levels_kept` (`flat_held` with h3);
- `FlatRenderer`'s two added methods with defaults; `CheckedFlat` and
  `CheckedPlaced` in core; `request_flat_checked`; `Make::PlacedChecked`;
  `commit_flat` uploading by `upload_checked` and choosing between the
  two batch calls;
- the demo: `Stage::set_levels_kept`; the window at levels kept 2; the
  `bench-second` group's four new kinds and blocks (the `crossing` block
  unchanged); the two-loop frame (h3).

It edits no test from before this design (h1 amends the back kinds'
assertions of its own h0 test, `tests/gpu_crossing_kinds.rs`) and no
protected file, changes no rule of
`SPEC.md` or `COUNTERS.md`, adds no field to a type an existing test
builds by a literal (`SecondBuilt`, `Committed`, `CommittedFlats`,
`FlatRef` and `Make` keep theirs; `Make` gains a variant, matched only
in `layer.rs`) [R: `Make` is matched only there].

## Not known

- Where `upload_flat`'s 10.8 ms goes: q5 removed its word vectors with
  no gain [M]; h4 profiles the cold frame once.
- Whether `compare` judges blocks present in only one build (h0's run
  against the commit before).
- Whether set-up frames change the timed frame's GPU state enough to
  differ from the split figures (h0's check).
- Paris 2048²'s crossing frames after q1 to q5b; Tiger's per-frame
  profile.
- Whether `DemoScene` is `Sync` for scoped threads (h3 finds out).
- The rasterize chains' share of `gpu_cb_plain` (OQ-43).
