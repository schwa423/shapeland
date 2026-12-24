# 033 — Spinext: less CPU work in a frame that remakes many shapes
Status: In review
Answers: OQ-44, in part (the overlap; not the feeding rule, which becomes
OQ-81). Amends, as "Amendments" says: design/015 (Summary, Terms "Commit",
"The calls", "Release order", "Errors", testing invariant L4), design/017
("The API": `commit_flat`'s order, `abandon`; "The demo under the second
preparation", steps 4 to 6 and the note on `Key`'s hash), design/018
section 3 (one method), design/019 (T2; and its triggers, only if step fc3
is built). No `SPEC.md` or `COUNTERS.md` rule, no kernel, no pixel.

## Summary

**Two items are proposed and seven are not. Neither proposed item is
built before one traced run of Paris has given the figure that decides
it; both figures and their thresholds are fixed below.**

| | Item | Kind | Helps | Bound, ms | Verdict |
|---|---|---|---|---|---|
| S | A miss goes to the renderer when its request returns, not at commit | work moved earlier; one 7 MB list deleted | frames whose GPU work is as long as their CPU work (Paris zoomed in) | 6.3 of 19.2 on `crossing-back-in`; 1.7 of 41.9 on `crossing-in`; 1.1 of 25.3 on `zoom` [I, differences of measured rows] | **propose**, if the trace shows 2 ms or more to win |
| M | The frame's own map of keys becomes the map of held rasters; no second map is built at commit | deleted work | every frame that requests many keys | 2.7 on `zoom` [I, one old profile's share] | **propose**, if the trace shows 1.5 ms or more in the layer's commit |
| | A frame-wide mark that skips the lookups (the rest of the study's 3b) | deleted lookups | as M | 0.6 [I] | reject: the same kind as step o2, which gave 0 of 6.6 [M] |
| | Shift inside `prepare` (6a) | deleted copy | first preparation only | 3.5 [I] | reject: no `bench-second` row prepares a shape on a steady frame |
| | One copy of segments (6b) | reworked copy | first preparation only | 3.5 [I] | reject: its like gave 0 of 4 [M] |
| | Trusted prepared shapes (6c) | deleted check | first preparation only | 2.2 [I] | reject for now: as 6a |
| | Three more found in the code | deleted work | steady frames | under 1 each [I, G] | none here; one goes to a step that needs no design |

The bounds are of different quantities (S: time the frame waits for the
GPU; M: CPU time) and are not added. S answers what design/019 left as
OQ-44. M changes the order in which stale rasters are released, from the
hash's to the order the earlier frame asked for them; one statement of
one frozen test changes with it (Q3).

**What the record says to expect.** S is bounded by measured rows, like
the changes that held up. M is bounded by a profile share, but it stops
building a table, the kind that returned 80 to 110% of its share (q1, q3);
changes that kept a table and searched it differently returned nothing or
lost (o2, q4) [M, the study's section 4]. A saving of CPU time alone has
not always reached the frame: cpu1's B took 0.7 ms off `frame_cpu` and no
steady `frame_wall` row was established faster [M, `cpu-savings-1.md`].
Both rules below are therefore on `frame_wall`.

## Terms

Those of design/015, 017, 019 and of
`research/spinext-cpu-frame-cost-findings.md` ("the study": shape, first
and second preparation, level, the four frames). In addition:

- **Streamed frame**: a frame whose misses reach the renderer one by one
  while the caller is still placing.
- **Obtained**: the raster ids and flat ids a frame in progress has from
  the renderer.
- **Due at once**: a retiree whose tag is the default value, at or below
  every renderer's `completed`.

[M] measured, source named · [R] read in the code · [I] inferred, basis
given · [G] guessed. Times are Paris-30k at 1280 × 800, `metal` in place,
back to back: the study's table (`j7-direct`, side A) unless
`spinext/reports/cpu-savings-1.md` is named. Lines are of branch
`spinext-cpu1` at `9bf5f8e`, under `spinext/crates/`. One M1 Max; nothing
here is known for another GPU or for Vulkan (D-103).

## Context

After step cpu1 a steady Paris zoom takes about 20 ms of CPU a frame
[M, `cpu-savings-1.md`]. What changes no behaviour is built (cpu1) or
being built (`spinext/steps/cpu2.md`: the cheap culling box, the placed
list's second copy, record lookups, the frame's copy, releases together).
What is left needs approved text amended. Out of scope: flattening ahead
(design/031), shared levels (design/027, 032), lent threads (D-125).

How a frame's time lies today [M, I]: the builder places every shape,
then hands all misses to the renderer in one batch at commit
(`spinext-retain/src/layer.rs` 626-723; `spinext-timing/src/demo/frame.rs`
1154-1218) [R]. The GPU gets its first work when 65 to 81% of the frame's
CPU time is spent.

| ms | `zoom` | `crossing-back-out` | `crossing-back-in` | `crossing-in` |
|---|---|---|---|---|
| `frame_wall` [M] | 25.31 | 21.72 | 19.21 | 41.86 |
| `frame_cpu` [M] | 20.41 | 18.66 | 11.07 | 38.21 |
| frame start to first GPU commit [M] | 13.42 | 12.22 | 7.44 | 27.53 |
| GPU time, early work and render [M] | 7.06 + 3.46 | 5.40 + 2.75 | 8.85 + 1.59 | 10.15 + 1.61 |
| wait beyond the render's own GPU time and 0.3 of wake-up [I] | 1.1 | 0 | 6.3 | 1.7 |

`crossing-back-in` is not special as a crossing: its paths are held, and
it is simply a frame of 20,592 larger shapes, whose GPU work (10.4 ms) is
as long as its CPU work (11.1). Any zoomed-in view is of that kind [I].

## Goals / Non-goals

Goals: for each candidate, what changes and where, the approved text it
amends, a rule fixed now, tests, a bound with its source, and whether it
survives design/023. Non-goals: threads; any change to `SPEC.md`,
`COUNTERS.md`, the conformance API or the `Renderer` trait; the first
preparation's path; a new flush trigger beyond step fc3.

## Design

### S. A miss goes to the renderer when its request returns

**Conclusion: the layer gains a streamed pair of calls beside the
existing ones; a streamed frame's placed fills reach `metal`'s queue
during the placing loop, so its full chains are committed while the loop
runs. For a caller that waits for each frame the chains, dispatches and
early flushes of a frame without prepared misses are today's. After an
error half-way nothing the frame obtained is held; GPU work already
committed for it is wasted.**

**What changes, and where.**

```rust
// spinext-core, trait FlatRenderer (design/018 section 3 gains one method)
/// `rasterize_checked_all` of one pair. On `metal`: no T2.
fn rasterize_checked(&mut self, flat: FlatId, c: &CheckedPlaced) -> Result<RasterId, Error> {
    self.rasterize_placed(flat, &c.placed())
}

// spinext-retain, impl Layer
/// `request_with`, the miss handed to `r` before the call returns: the
/// frame's uploads not yet made (`upload_checked`, in request order), then
/// the fill (`rasterize`, `rasterize_placed` or `rasterize_checked`).
pub fn request_streamed<R: FlatRenderer + ?Sized, E: From<Error>>(
    &mut self, r: &mut R, key: K,
    make: impl FnOnce(&mut Preparer, &mut Flats<'_>) -> Result<(Make, V), E>,
) -> Result<Want, E>;
/// Ends a streamed frame: one `rasterize_all(&[])`, then what a
/// successful `commit_flat` does.
pub fn commit_streamed<R: FlatRenderer + ?Sized>(&mut self, r: &mut R)
    -> Result<(Committed<V>, CommittedFlats), Error>;
```

- **`spinext-retain`** (`layer.rs`). A frame is streamed from its first
  `request_streamed`; the four existing calls panic on a streamed frame
  and the two new ones on a frame that is not (a caller's bug, as `commit`
  on a placed miss is today, 367-370). The closure's side is untouched:
  `Flats`, `FlatRef::Pending(i)`, `request_flat_checked`, and design/032's
  `request_path` work as they do. The layer keeps, per want, the id it
  obtained; the list of placed misses (`placed`, 244; about 7 MB a Paris
  frame [I, 50,620 entries of about 136 bytes]) and of prepared misses is
  not kept. `request`, `request_with`, `commit`, `commit_flat` and their
  tests stay as they are.
- **`spinext-core`** (`flat_renderer.rs`): the method above, with its
  default. `cpu` and `simd` take the default: they rasterize at the call,
  as they do today at commit, so their total work is equal [R, 23-52].
- **`spinext-metal`** (`renderer.rs`): `rasterize_checked` is the witness
  check of 3944-3948 and `place_flat` (3998-4065) for one pair, without
  `tail_trigger`. T1 is unchanged (4017-4028): the early flush when a fill
  does not fit the open chain. The final T2 comes from `commit_streamed`'s
  `rasterize_all(&[])`, whose `tail_trigger` reads the whole queue
  (1952-1961) [R].
- **Demo** (`demo/frame.rs`, `full`, 936-1281): under the second
  preparation the renderer is passed into the placing loop and the two
  requests (1083, 1120) become `request_streamed`; the commit closure
  calls `commit_streamed`. The call must be statically dispatched and the
  loop stays one loop: step h3's lesson is that cutting the loop in two
  cost 0.8 to 0.9 ms a steady frame (D-125). The first preparation (`build`,
  747-776) is not moved: its frames wait 0.4 ms beyond the render [I].

**Why single calls and not slices through the batch calls.** Each batch
call ends in T2, and a group makes at most four early flushes
(`EARLY_SETS`, `model/timeline.rs` 60; the guard, `renderer.rs` 1917-1942)
[R]. Slices would spend the four on quarter chains and leave the rest of
a Paris frame's 2 to 5 chains [M, design/019] for the render call: worse
than today.

**What an error half-way undoes.** Today a failing request or `abandon`
touches no renderer, because nothing has reached it (layer.rs 320-322,
802-817); only a failing `commit_flat` releases what it obtained
(design/017). Streamed:

| Event | The layer | The renderer |
|---|---|---|
| `request_streamed` fails (the closure, an upload, the fill) | as before the frame's first request: held rasters, flats and figures, both levels, retirees, the issued value; the frame's state dropped | every obtained raster and flat released before the call returns (`release`, `release_flat`: neither waits or commits); it holds the set it held |
| `abandon()` on a streamed frame (the caller gives up; no renderer at hand) | as above, and the obtained become retirees due at once, after the existing ones, in the order obtained | unchanged until the caller's next `take_retired` or `release_due_flat` |
| `take_all` mid-frame | returns held, then retirees, then the frame's obtained rasters; its obtained flats become flat retirees due at once | the caller releases |
| `forget_all` | forgets them with the rest | dropped |
| `commit_streamed` fails | as the first row | as the first row |

What remains after an undo, none of it in a pixel: the ids are used up
(ids are never reused); chains already committed for the frame run to
their end and their rasters, released while in flight, fold later as
pending releases do (design/014; D-72 covers a compaction meanwhile); the
pool and the arena gain holes, which may make a compaction due; counters
and logs count the work. A failed `commit_flat` leaves the same kinds of
trace today, less the GPU work. The demo's `Stage::build` releases the
retirees of a failed frame at once, so a failed frame leaves the renderer
holding what it held (the promise of `second_failed_commit_leaves_the_stage`).

**Order of ids.** Today a frame's prepared misses get their ids before
its placed ones; streamed, ids follow request order. A frame without
prepared misses (every steady Paris frame: 0 refused [M,
`gpu-transform-g7.md`], clipped shapes only in deep views) gets the same
ids, queue, chains and pool layout as today for a waiting caller [I, from
the triggers as read]. A frame with both kinds gets the same rasters
under other ids, and its flushes may hold other fills.

**The bound, and what T1 alone reaches.** The bound is the wait beyond
the render's own GPU time, the table's last row. T1 fires only when a
full chain has accumulated, so the first commit moves to the point in the
loop where the first chain closes: with two chains about half-way, 7.4 ms
to about 3.5 to 4 on `crossing-back-in` [I], which would give 15 to 16.5
of 19.2 ms. A frame of one chain or less has no T1, and S would move only
its T2 by the length of the commit (under 1 ms). Then the gain needs:

**Step fc3, conditional: a first cut at a quarter chain.** On a streamed
frame the group's first early flush is made when the queue's bound
reaches the tail floor (2^19 pieces), full chains after it as today;
`EARLY_SETS` becomes 5 so that a frame of four chains keeps every flush
early. Fixed by the calls for a waiting caller. It costs one more chain a
frame of more than a quarter chain: 0.22 to 0.26 ms of GPU [M, design/019
Terms], not a number that grows with shapes (D-84 read as allowing it:
Q5). The GPU may idle between the quarter and the next chain, and an idle
GPU slows (OQ-45).

**Hazards.** (1) The loop gains a renderer call a shape; if steady frames
get slower the rule drops S. (2) The GPU's clock follows when work
arrives (OQ-45; `probe-clk`): GPU rows are reported, not judged, and the
rule is on `frame_wall`. (3) Shapes arrive slower than the GPU rasterizes
them, so the GPU idles between chains (OQ-44's own warning).

**Rule, fixed now.** 16 runs a side, group `bench-second`, S's commit
against the one before it. **Kept if `frame_wall` of
`bench-second/paris-1280x800/crossing-back-in` is established at least
2.0 ms less. Dropped if any `frame_wall` or `frame_cpu` row of Paris
`zoom`, `rotate` or `fracpan`, at either size, or any Tiger `frame_wall`
row, is established slower twice (D-66).** fc3 is judged the same way
against S alone and must add at least 1.0 ms on the same row.

**Survives design/023:** yes [I]. The per-tile path keeps rasters made
by flushes before the render and is timed "with early commits" (its step
pt0b); S is in the layer and the triggers, not in a kernel. Its bound
moves with the raster work's GPU time.

### M. One map a frame

**Conclusion: the layer keeps the last frame's wants as a list and the
map the frame built to find duplicate keys; at commit the two are swapped
in, and no second map is built or dropped. Stale rasters are retired in
the order the retired frame asked for them.**

**What is deleted.** At every commit `finish` (layer.rs 401-425) builds a
new map of held rasters with one insert a want, then walks the old map,
probes each of its keys in the new one, and drops it [R]. On a Paris zoom
that is 50,620 inserts of about 112 bytes each into a fresh table of
about 7 MB [I, the key's 88 bytes, the id and value, 65,536 slots], its
allocation, and the old table's release, though the frame already built a
map from the same keys to their wants (`index`, 235, filled at 329-346).

**What changes, in `spinext-retain` only.** `held` becomes a pair: the
held frame's wants in request order, each resolved to its raster and
value in place at commit, and that frame's `index`. A request looks its
key up in the frame's `index` (as today), then in the held index, which
gives the position in the held list. Commit: resolve the wants in place;
walk the old list in order, retiring each key the new index lacks; swap
list and index with the frame's; clear the pair swapped out. `take_all`
returns the held list in its order. `len`, `bytes_held`, hits, misses,
wants and `Committed` are as today. Memory is about equal: the table that
was allocated a frame is now kept [I].

**The order.** design/015 "Release order" keeps the hash map's iteration
order so that the migration matched the builder before it. That order
exists only while the second map does. The new one: **retirees in the
order the retired frame requested them; `take_all` the same.** The order
decides which header slot each next raster takes in `metal`'s pool (the
last released first) and the layout after a compaction; no raster and no
pixel. design/015's "Not known" records that no effect of the order on
GPU time was found on a Paris zoom, and that nothing else was looked at.

**What it costs a hit.** One more load: the held index gives a position,
the list gives the raster. Frames that hit every key (a still scene, a
fractional pan back to a phase seen) pay it; no bench block is of that
kind.

**Bound: 2.7 ms on `zoom`** [I: the study's share for the end of commit
from one profile of an older tree, carried to today's total]. The walk
with its probes stays, so M reaches less than the whole; 1 to 2 ms [G].

**Rule, fixed now.** As S's: 16 runs a side, M's commit against the one
before it. **Kept if `frame_wall` of `bench-second/paris-1280x800/zoom`
is established at least 1.0 ms less. Dropped if any `frame_wall` row of
`bench-second` or `bench` is established slower twice (D-66).** GPU rows
are reported with the pool's log, since the order changes the pool's
layout.

**Survives design/023:** yes [I]: the layer's keys and maps are outside
what design/023 changes.

### Not proposed

**The frame-wide mark (the rest of the study's change 3b).** A caller's
mark that says "no key of this frame can equal a held key" would skip the
held lookup at each request and the probe at each retiree: two hashes and
two probes a shape, 0.6 ms by the profile [I]. Kind: deleted lookups, but
it is what step o2 did (four hashes a key made one; predicted 6.6 ms,
gave 0 [M]). It needs a new public call and a promise from the caller.
Shortening the key by its frame-wide 40 bytes is a reworked map. Neither
is built. Survives design/023: yes, were it built.

**Change 6, the first preparation.** Its frames are `bench`'s, which no
default path draws since design/017's g7; under the second preparation a
shape is prepared only when refused or clipped, 0 shapes on Paris's steady
frames [M, `gpu-transform-g7.md`]. So no `bench-second` row can judge any
of the three, and none helps the frame this doc is for.

| | Changes what behaviour | Kind | Bound [I, the older profile] | Survives 023 |
|---|---|---|---|---|
| 6a. The shift added inside `prepare` | none in output if the sum is formed first, as today's copy forms it; a new public entry in `spinext-core` | deleted copy and allocation | 3.5 ms and part of 2.5, `bench` full redraw | yes |
| 6b. Segments copied once, not to the queue and then to staging | which buffer a flush writes; what releasing a queued fill leaves | reworked copy: step q5's first item, the same in the arena, gave 0 of about 4 [M] | 3.5 | no: it is in the rasterize stage design/023 replaces |
| 6c. Prepared shapes with a witness, not validated again | the renderer no longer checks a fill that carries a witness only `spinext-core`'s preparer can make, as design/018 section 3 did for flat paths | deleted check; h2, its like, gave 0.6 of 1.76 [M] | 2.2 | yes |

6c trusts a value made in this process by the code that would check it.
OQ-79 asks whether a claim carried by a file may be trusted; 6c neither
answers it nor leans on it. Under the second preparation a prepared miss
is today validated twice (layer.rs 630-637, then `renderer.rs`
3751-3753); 6c would remove both, for shapes that number 0 on Paris.
6c is the one to take up if the first preparation becomes a default path
again (OQ-82).

**Found in the code, all deleted work, none built here.**

1. `place_figures` computes per shape what is the same for the whole
   frame: the finiteness of M, ‖M‖ with its square root, and, per path
   exponent, the four products of G5 (`spinext-core/src/flat.rs`
   806-868) [R]. Under 0.3 ms [G, 50,620 × about 5 ns]. No behaviour
   changes if the bits are equal, so it needs no design: a step under
   D-83 item 1, after cpu2.
2. With S the raster's id is known when the request returns, so the
   frame's instances could be written in the placing loop and the
   `assemble` pass dropped (under 1 ms [I]). It changes what a `Want`
   is. Not proposed; looked at again only if the trace shows `assemble`
   above 1 ms.
3. Every raster of a zoom lives one frame, yet gets an id, a pool slot
   and a release of its own (the releases alone 0.5 ms [I]). That is
   design/012's "raster lifetime classes" and what design/023 decides;
   not here.

Also read and left: the render call's validation of a frame the layer
built (part of 1.35 ms [I]); skipping it needs a trusted frame across the
protected `Renderer` trait.

### Waiting for the traced run

One traced run of `bench-second` on Paris at 1280 × 800 (`run --trace`;
slices as `spinext/TRACE.md`). Each figure and what it decides:

| Figure | Read from | Decides |
|---|---|---|
| F1. How long the GPU still runs flush work after the render call returns, `crossing-back-in` | `wait` less the render's GPU slice; or the last flush's GPU slice against `render_call`'s end | 2 ms or more: S goes on. Less: S is dropped, since its rule cannot be met. [I today: 6.3] |
| F2. Where the first chain closes, same frame | `chains`, and the first early flush's `fills` over `placed` | at 60% of the shapes or sooner: S with T1 alone. Later, or one chain: S only with fc3 (Q5) |
| F3. The length of `place_instances`, `zoom` and `crossing-back-in` | the slice | with F2, the predicted first commit; replaces "11 to 12 ms" [I] |
| F4. The layer's own time in commit, `zoom` | `layer_commit` less the renderer's slices under it | 1.5 ms or more: M is built. Less: dropped, since the walk that stays is part of it. [I today: 2.7] |
| F5. `assemble`, `zoom` | the slice | above 1 ms: item 2 of the list above is looked at again |

### Amendments

- **design/015.** Summary and "Commit": a miss is rasterized in one
  `rasterize_all` at commit, *or, in a streamed frame, when its request
  returns*. "The calls": the two new calls; `abandon` on a streamed frame
  retires what the frame obtained, due at once. "Errors" and L4: after a
  failed streamed request or commit the renderer *holds the set* it held;
  ids, holes and committed GPU work are not undone. "Release order" and
  `take_all`: request order of the retired frame (M).
- **design/017.** "The API": `commit_flat`'s order (uploads, prepared,
  placed) holds for frames that are not streamed; "`abandon` ... with no
  renderer call" likewise. "The demo under the second preparation": steps
  4 to 6 use the streamed calls; the note that the retired list's order
  follows `Key`'s hash lapses with M (the hand-written hash stays).
- **design/018 section 3.** `FlatRenderer::rasterize_checked`.
- **design/019.** T2 is also made by a `rasterize_all` of no fills. With
  fc3 only: the first cut and `EARLY_SETS` = 5.
- **`spinext/TRACE.md`.** On a streamed frame the flush rows lie under
  `place_instances`; the names test follows.
- **One existing test.** `demo/frame_oracle.rs` 545-548 (the frozen
  builder's stale list) lists the previous frame's keys in request order,
  and its header says so (M; Q3). No other existing test is edited:
  `layer_model.rs` compares retirees as sets [R, 1123-1130].

### Steps

Each ends with `scripts/presubmit.sh` green and the GPU suites with
`SPINEXT_REQUIRE_METAL=1`; tests come from an agent other than the
builder. S and M are independent and are each judged alone against the
commit before them, on one side branch off `spinext` (D-83 item 3),
merged only when this design is approved and the rule keeps them.

| Step | What | Needs | Must pass |
|---|---|---|---|
| fc0 | Read F1 to F5 from the traced run; this doc finished with them | the trace | the table above filled in |
| fc1-t | The streamed model tests, committed ignored | F1 | compile against fc1's signatures |
| fc1 | `rasterize_checked`; `request_streamed`, `commit_streamed`; `metal`'s override | fc1-t | fc1-t; every existing test unedited |
| fc2-t | Demo equality and failure tests | fc1 | pass against a test-only copy of today's second pass |
| fc2 | The demo's second pass streamed; `TRACE.md`; the judged timing | fc2-t | fc2-t; S's rule |
| fc3 | The first cut, only by F2 and Q5 | fc2 kept or short by its rule | flush logs fixed for a waiting caller; its rule |
| fc4-t | M's tests; the oracle's statement | F4 | pass on the new order, fail on the old |
| fc4 | M; the judged timing | fc4-t | fc4-t; M's rule |

**Predictions, each false as stated.** P1: `crossing-back-in`
`frame_wall` 18.8 [M, `cpu-savings-1.md`] to 15 to 16.5 ms; false above
16.8. P2: steady `zoom` `frame_wall` between 1.1 less and equal; false if
established slower. P3: for a waiting caller, a frame without prepared
misses has today's `FlushLog` and `PoolLog` under S without fc3; false at
the first difference. P4: M takes 1 to 2 ms off `zoom`'s `frame_cpu`
[G]; false under 1.0 on `frame_wall`. P5: under M every frame's pixels
and `FrameLog` are today's; `PoolLog` differs.

## Portability notes

Core-portable: the layer's streamed contract and M's storage
(`spinext-retain` stays on `spinext-core` and `std` only), and the one
trait method. Spinext's: the triggers and sets in `spinext-metal`.
Nothing enters Shapeland's renderer abstraction; Forma is not touched.
S's gain rests on three things observed on one Apple GPU under Metal: a
commit that is cheap and not waited for, a GPU that starts at the commit,
and a clock that follows the load. On Vulkan an early flush is a queue
submit of its own; whether it overlaps as well, and what the extra
wake-ups cost a phone, is not known (D-103). S adds no dispatch; fc3 adds
one chain a frame, whatever the number of shapes.

## Testing plan

- **S, model** (`spinext-retain/tests/flat_layer_streamed.rs`, seeded,
  against a shadow and the fake renderer of `flat_layer.rs`): streamed
  requests (hit, placed, prepared, with an upload, a key twice), failures
  scripted at the closure, the upload, the fill and the commit, `abandon`,
  `take_all` and `forget_all` mid-frame. Invariants: N1 each miss reached
  the renderer before its request returned, uploads before the fill that
  names them, in request order; N2 after any failure the layer equals its
  state before the frame and the renderer holds the set it held; N3 after
  `abandon` the obtained are retirees due at once, each released once;
  N4 the same sequence through `request_with` and `commit_flat` gives the
  same hits, misses, wants and retirees, and equal raster values; N5
  mixing the two kinds of call in a frame panics. Mutations each shown
  failing: the unwinding skips flats; `abandon` drops without retiring;
  the fill before its upload; the final `rasterize_all` left out (seen on
  `metal` by the early count).
- **S, demo** (fc2-t): today's second pass frozen as test-only code;
  over the scripted views of every `bench-second` kind and seeded mixes,
  `Built` and `SecondBuilt` equal field by field, pixels equal on `cpu`,
  `simd` and `metal` (R46), ids and `metal`'s logs equal on frames
  without prepared misses. A frame failing after a forced early flush
  (the hooks' small piece capacity): no wait counted, the held set as
  before, the next frame's pixels equal `cpu`'s.
- **M** (fc4-t): a test that pins request order for retirees and
  `take_all`; `layer_model.rs` and the `flat_layer*` files unedited; the
  oracle tests with its one statement changed; `allocation.rs` extended:
  a commit of a frame no larger than the last allocates nothing.

## Alternatives considered

- **A cap on flushes in flight** (design/019's alternative; OQ-44's
  rule): feeds the GPU from the first shape, but every caller's logs then
  follow GPU timing. Not needed for T1 or for fc3; it stays open as OQ-81.
- **Slices through the batch calls**: spends the four early sets on
  quarter chains (above).
- **Streaming only once the frame cannot fail** (a first pass that
  checks every instance): a second loop over the instances, which is what
  cost h3 its steady frames.
- **`abandon(r)`**: a renderer in `abandon`'s signature changes every
  caller and test of it; retiring due at once does the same with none.
- **M with the hash order kept**: needs the second map built, which is
  the work M deletes.
- **M only for frames of the second preparation**: two ways of holding
  rasters in one layer, to spare one statement of one test.
- **Placing on a second thread**: at most 3 ms [I, the study] against
  h3's record. Not proposed.

## Open questions introduced

- **OQ-81 — How the GPU is fed when shapes arrive slower than it
  rasterizes them.** What is left of OQ-44 after S: a cap on flushes in
  flight, or cuts smaller than a chain beyond fc3's first. Taken up from
  fc2's and fc3's reports.
- **OQ-82 — Whether the first preparation stays a path worth tuning.**
  It decides 6a and 6c. Today it draws `bench`, refused shapes and clipped
  ones.

## Questions for the owner

**Q1. Hand shapes to the GPU while the frame is still being laid out
(S)?** (a) Yes, on a side branch, if the traced run shows at least 2 ms
of GPU work still running after the CPU has finished on a zoomed-in
frame; kept only if that frame gets 2 ms shorter and steady zooming gets
no slower (pick). (b) Yes, with the earlier first hand-over (Q5) from the
start. (c) No.

**Q2. What may be left behind when a frame fails half-way.** (a) Nothing
the frame made is kept; GPU work already started for it is thrown away
and its handles are used up (pick: the same promise as today, except that
the work was started). (b) Hand over nothing until a first pass has shown
the frame cannot fail: a second pass over every shape, of the kind that
made steady frames slower before.

**Q3. The order in which shapes no longer drawn are released.** Today it
is an accident of a hash table; nothing visible depends on it, but one
frozen test and two design docs state it. (a) The order the earlier frame
asked for them, everywhere, with that test's one statement changed
(pick). (b) Only under the second preparation, with two ways of
bookkeeping kept side by side. (c) Leave it; M is not built.

**Q4. The three leftovers of the first preparation (6a to 6c).** (a)
None now; "trusted prepared shapes" is taken up if that path becomes a
default again (pick). (b) Trusted prepared shapes now, judged on `bench`.
(c) All three.

**Q5. If a zoomed-in frame's shapes fit one batch, an earlier first
hand-over (fc3)?** It costs one more batch a frame, 0.22 to 0.26 ms of
GPU, a fixed number whatever the scene. (a) Allowed as its own judged
step, D-84 read as permitting one more batch a frame (pick). (b) No: S
with full batches only, dropped if that does not reach 2 ms.

## What approval covers

The picks above (or the owner's answers); steps fc0 to fc2 and fc4 with
their rules and tests; fc3 only under Q5 (a); the amendments as listed,
the one statement of `demo/frame_oracle.rs` included. It does not cover:
the `Renderer` trait, `SPEC.md`, `COUNTERS.md`, the conformance API, any
other existing test, the first preparation's path, the frame-wide mark,
change 6, or a cap on flushes in flight. A step that needs one of these
stops and asks.

## Not known

- F1 to F5: the traced run.
- Whether S's call a shape costs steady frames CPU time: fc2's timing.
- Whether a frame streamed with prepared misses (deep views) keeps every
  log a test pins: fc2-t names each before the build.
- Whether request-order release moves GPU time through the pool's
  layout: fc4's GPU rows.
- How many chains a zoomed-in Paris frame holds at 2048 × 2048: the same
  traced run at that size, if fc3 is taken.
- Any of this on another GPU, or on Vulkan.
