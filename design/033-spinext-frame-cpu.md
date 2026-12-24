# 033 — Spinext: less CPU work in a frame that remakes many shapes
Status: Approved (2026-12-24)
Answers: OQ-44, in part (the overlap; not the feeding rule, which becomes
OQ-81). Amends, as "Amendments" says: design/015 (Summary, Terms "Commit",
"The calls", "Release order", "Errors", testing invariant L4), design/017
("The API": `commit_flat`'s order, `abandon`; "The demo under the second
preparation", steps 4 to 6 and the note on `Key`'s hash), design/018
section 3 (two methods), design/019 (T2; how a group closes). No `SPEC.md`
or `COUNTERS.md` rule, no kernel, no pixel.

## Summary

**Two items are proposed, the second on top of the first, and seven are
not. S waits for nothing. M's work is there in the traced run (2.9 ms in
the layer's commit on a steady zoom); it is built after S if a second
traced run, on a tree with step cpu2, still shows 1.5 ms.**

| | Item | Kind | Helps | Bound, ms | Verdict |
|---|---|---|---|---|---|
| S | A miss goes to the renderer when its request returns, not at commit | work moved earlier; one 7 MB list deleted | frames whose GPU work is as long as their CPU work (Paris zoomed in) | 6.3 of 19.2 on `crossing-back-in`; 1.7 of 41.9 on `crossing-in`; 1.1 of 25.3 on `zoom` [I, differences of measured rows] | **propose** |
| M | The frame's own map of keys becomes the map of held rasters: no second map is built at commit and no key is probed to retire | deleted work | after S, every frame that requests many keys | 2.9 on `zoom`, less a copy cpu2 removes [M, `cpu-trace-paris.md`] | **propose, after S and only if S is kept**; needs 1.5 ms or more left in the layer's commit on a tree with cpu2 |
| | A frame-wide mark that skips the held lookup (the rest of the study's 3b) | deleted lookups | as M | under 0.6 [I] | reject: a promise from the caller for one lookup a shape |
| | Shift inside `prepare` (6a) | deleted copy | first preparation only | 3.5 [I] | reject: no `bench-second` row prepares a shape on a steady frame |
| | One copy of segments (6b) | reworked copy | first preparation only | 3.5 [I] | reject: its like gave 0 of 4 [M] |
| | Trusted prepared shapes (6c) | deleted check | first preparation only | 2.2 [I] | reject for now: as 6a |
| | Three more found in the code | deleted work | steady frames | under 1 each [I, G] | none here; one goes to a step that needs no design |

**Why M comes after S.** On a steady Paris zoom the GPU sets the pace
from the frame's first commit on: the render call returns at 19.93 ms and
the early flushes end at 20.48 at the earliest [I, `j7-direct` side A:
`early_bubble` 13.42 + `early_window` 6.51; 13.42 + `gpu_flush` 7.06].
CPU work removed after that commit only makes the render call wait
longer. Step cpu1 showed both cases [M, `cpu1-A`, `cpu1-B`, each against
`fe03a13`]: A, work before the first commit, took 1.5 ms off `frame_cpu`
and 1.8 off `frame_wall`; B, mostly work after it, took 0.7 off
`frame_cpu` and nothing established off `frame_wall`. M's work is the end
of commit, after that point. With S the first commit moves into the
placing loop and the CPU becomes the longer side of a steady zoom [I];
only then can M reach `frame_wall`. Both rules are on `frame_wall`. The
two bounds are of different quantities and are not added.

S answers what design/019 left as OQ-44. M changes the order in which
stale rasters are released, from the hash's to the order the earlier
frame asked for them; the frozen builder of one test module changes with
it (Q3).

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

[M] measured, source named · [R] read in the code · [I] inferred or
computed here, basis given · [G] guessed. Times are Paris-30k at
1280 × 800, `metal` in place, back to back, from
`spinext/reports/data/j7-direct`, side A, unless another table is named;
"the trace" is `spinext/reports/cpu-trace-paris.md` (build `fe03a13`).
Lines are of branch `spinext-cpu1` at `9bf5f8e`, under `spinext/crates/`.
One M1 Max; nothing here is known for another GPU or for Vulkan (D-103).

## Context

A steady Paris zoom took 20.4 ms of CPU a frame before step cpu1, whose
three savings were each timed alone (`spinext/reports/cpu-savings-1.md`);
the tree with all three is not timed yet. What changes no behaviour is
built (cpu1) or being built (`spinext/steps/cpu2.md`: the cheap culling
box, the placed list's second copy, one record lookup a shape). What is
left needs approved text amended. Out of scope: flattening ahead
(design/031), shared levels (design/027, 032), lent threads (D-125).

The builder places every shape, then hands all misses to the renderer in
one batch at commit (`spinext-retain/src/layer.rs` 626-723;
`spinext-timing/src/demo/frame.rs` 1154-1218) [R]. In the four frames
below the GPU gets its first work when 66 to 72% of the frame's CPU time
is spent [I]. The placing loop alone is 10.2 ms on `zoom` and 5.2 on
`crossing-back-in`, and the CPU then waits 4.8 of 25.5 and 8.1 of 19.3 ms
for the GPU [M, the trace].

| ms | `zoom` | `crossing-back-out` | `crossing-back-in` | `crossing-in` |
|---|---|---|---|---|
| `frame_wall` [M] | 25.31 | 21.72 | 19.21 | 41.86 |
| `frame_cpu` [M] | 20.41 | 18.66 | 11.07 | 38.21 |
| frame start to first GPU commit [M] | 13.42 | 12.22 | 7.44 | 27.53 |
| GPU time, early work and render [M] | 7.06 + 3.46 | 5.40 + 2.75 | 8.85 + 1.59 | 10.15 + 1.61 |
| wait beyond the render's own GPU time and 0.3 of wake-up [I] | 1.1 | 0 | 6.3 | 1.7 |

`crossing-back-in` is not special as a crossing: its paths are held, and
it is a frame of 20,592 larger shapes whose GPU work (10.4 ms) is as long
as its CPU work (11.1). Any zoomed-in view is of that kind [I]. Its
flushes run at least 5.75 ms past the render call's return [I, `gpu_flush`
8.85 less `early_window` 3.10]. It holds 3 chains, all committed early, as
every steady Paris kind does at this size; 5 chains, 4 of them early, at
2048 × 2048 [M, `runs.tsv`, items `chains`, `early`].

## Goals / Non-goals

Goals: for each candidate, what changes and where, the approved text it
amends, a rule fixed now, tests, a bound with its source, and whether it
survives design/023. Non-goals: threads; any change to `SPEC.md`,
`COUNTERS.md`, the conformance API or the `Renderer` trait; the first
preparation's path; a new flush trigger (OQ-81); images and blurs, whose
callers use no layer (`cards/play.rs` 531-538) [R].

## Design

### S. A miss goes to the renderer when its request returns

**Conclusion: the layer gains a streamed pair of calls beside the
existing ones; a streamed frame's placed fills reach `metal`'s queue
during the placing loop, so its full chains are committed while the loop
runs. For a caller that waits for each frame, a frame without prepared
misses gets today's ids, chains, dispatches, early flushes and pool
layout. After an error half-way nothing the frame obtained is held; GPU
work already committed for it is wasted.**

```rust
// spinext-core, trait FlatRenderer (design/018 section 3 gains two methods)
/// `rasterize_checked_all` of one pair. On `metal`: no T2, no trace slice.
fn rasterize_checked(&mut self, flat: FlatId, c: &CheckedPlaced) -> Result<RasterId, Error> {
    self.rasterize_placed(flat, &c.placed())
}
/// `release` of each raster, then `release_flat` of each flat, in order:
/// the default. On `metal`: one pass over the queues, however many.
fn release_obtained(&mut self, rasters: &[RasterId], flats: &[FlatId]) -> Result<(), Error> {
    rasters.iter().try_for_each(|&id| self.release(id))?;
    flats.iter().try_for_each(|&id| self.release_flat(id))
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
  `request_streamed`. A call of the other kind on a frame that already
  holds a request panics (a caller's bug, as `commit` on a placed miss is
  today, 367-370); **a frame without requests may be ended by any
  commit**, which retires every held raster as today (356-357): the demo
  makes no request when every instance is culled (`demo/frame.rs`
  1046-1048, 1172-1175) [R]. The closure's side is untouched: `Flats`,
  `FlatRef::Pending(i)`, `request_flat_checked` and design/032's
  `request_path`. The layer keeps, per want, the id it obtained; the lists
  of placed misses (`placed`, 244; about 7 MB a Paris frame [I, 50,620
  entries of about 136 bytes]) and of prepared misses are not kept. The
  four existing calls and their tests stay.
- **`spinext-core`** (`flat_renderer.rs`): the two methods with their
  defaults. `cpu` and `simd` take them: they rasterize at the call, as
  they do today inside the batch, so their total work is equal [R].
- **`spinext-metal`** (`renderer.rs`): `rasterize_checked` is the witness
  check of 3944-3948 and `place_flat` (3998-4065) for one pair, without
  `tail_trigger` and without a `scope!`: a slice a shape would be 50,620
  events a frame. T1 is unchanged (4017-4028). The final T2 comes from
  `commit_streamed`'s `rasterize_all(&[])`, whose `tail_trigger` reads the
  whole queue (1952-1961) [R]. `release_obtained` is below.
- **Demo** (`demo/frame.rs`). `full` (936-1281) serves both preparations,
  and its loop and its commit closure cannot both borrow the renderer. It
  becomes generic over one private trait with a request and a commit,
  implemented twice: for the first preparation over `R: Renderer + ?Sized`
  with today's calls, unchanged in what it runs; for the second over a
  concrete `R: FlatRenderer` with the streamed calls. Each holds the
  renderer once, and each is compiled for its type, so the call a shape
  can be inlined. The loop stays one loop: cutting it in two cost step h3
  0.8 to 0.9 ms a steady frame (D-125).

**Why single calls and not slices through the batch calls.** Each batch
call ends in T2, and a group makes at most four early flushes
(`EARLY_SETS`; the guard, `renderer.rs` 1917-1942) [R]. Slices would
spend the four on quarter chains and leave the rest for the render call.

**What an error half-way undoes.** Today a failing request or `abandon`
touches no renderer (layer.rs 320-322, 802-817); only a failing
`commit_flat` releases what it obtained (design/017). Streamed:

| Event | The layer | The renderer |
|---|---|---|
| `request_streamed` or `commit_streamed` fails | as before the frame's first request: held rasters, flats and figures, both levels, retirees, the issued value; the frame's state dropped | one `release_obtained` of everything the frame obtained, before the call returns; it holds the set it held |
| `abandon()` on a streamed frame (no renderer at hand) | as above, and the obtained become retirees due at once, rasters and flats each after the existing ones, in the order obtained | unchanged until the caller releases them: the rasters it takes with `take_retired`, by `release_obtained`; the flats by `release_due_flat` |
| `take_all` mid-frame | returns held, then retirees, then the frame's obtained rasters; its obtained flats become flat retirees due at once | the caller releases |
| `forget_all` | forgets them with the rest | dropped |

- **The undo is linear.** `release` of one queued fill searches the queue,
  removes from it and rebuilds the open chains from every queued fill
  (`renderer.rs` 1965-1986, 2874-2892) [R]. A streamed frame can fail with
  most of a chain queued, about 17,000 fills on a Paris zoom [I]; one
  `release` each would be near a second. `metal`'s `release_obtained`
  polls, learns and folds once a call, marks the slots, drops the queued
  ones in one pass over each queue and rebuilds once; the renderer is then
  as after one `release` each. It never waits or commits.
- **The demo** releases a failed frame's leftovers in `build_second`
  itself, so every caller of `build_frame_second` is covered: after the
  layer's `abandon`, the rasters of `take_retired` by `release_obtained`
  and the flats by `release_due_flat`. A flat retired just before the
  failing frame, which a successful frame would have released at its end,
  is released then too.
- **The group.** design/019's group closes only at a flush that is not
  early (1879-1893) [R]. `release_obtained`, when it leaves both queues
  empty and the group made an early flush or deferred one, closes the
  group as a flush with nothing queued does: no commit, no wait, the
  deferrals counted in the log it records. A call with nothing to release
  closes such a group as well. So the frame after a failed one starts at
  early set 0, may make early flushes and may compact. That frame may still
  find an early set busy with the failed frame's chains, which nobody
  waited for, and then defers: its early count follows GPU timing once.
- **What remains**, none of it in a pixel: the ids are used up; chains
  already committed run to their end, and their rasters fold later as
  pending releases do (design/014; D-72); the pool and the arena gain
  holes; counters and logs count the work.

**What differs on a frame that succeeds.**

- Ids follow request order; today prepared misses get theirs first. A
  frame with both kinds (deep views: clipped shapes; 0 refused on Paris
  [M, `gpu-transform-g7.md`]) gets the same rasters under other ids, and
  its flushes may hold other fills.
- On a cold crossing the uploads lie between the fills. Whether the arena
  is compacted is decided at a group's first flush, by holes against live
  words (`renderer.rs` 2021-2032; `flat.rs` 376-378) [R]; streamed, about
  a third of the frame's uploads are live by then, where today all are.
  A cold crossing that follows another may so copy the arena where today
  it does not [I].

**The bound.** The wait beyond the render's own GPU time, the table's
last row. T1 fires when a full chain has accumulated; with three chains
the first closes between a third and a half of the piece bound [I], so
the first commit of `crossing-back-in` moves from 7.4 ms to about 3 to 4,
inside a loop of 5.2 ms [M, the trace]. Where that point lies in the loop
is not known exactly: 30,028 of the frame's 50,620 loop steps are culled
and no slice shows where.

**Hazards.** (1) The loop gains a renderer call a shape. (2) The GPU's
clock follows when work arrives (OQ-45; `probe-clk`): GPU rows are
reported, not judged. (3) Shapes arrive slower than the GPU rasterizes
them, so the GPU idles between chains (OQ-44's own warning).

**Rule, fixed now.** 16 runs a side, group `bench-second`, S's commit
against the one before it. **Kept if `frame_wall` of
`bench-second/paris-1280x800/crossing-back-in` is established at least
2.0 ms less. Dropped if any `frame_wall` row of `bench-second`, or
`frame_cpu` of Paris `zoom`, `rotate` or `fracpan` at either size, is
established slower twice (D-66).**

**Survives design/023:** yes [I]. The per-tile path keeps rasters made
by flushes before the render and is timed "with early commits" (its step
pt0b); S is in the layer and the triggers, not in a kernel.

### M. One map a frame

**Conclusion: the layer keeps the last frame's wants as a list and the
map that frame built to find duplicate keys; at commit the frame's list
and map take their place. No second map is built or dropped, and no key
is hashed or probed to find the stale ones. Stale rasters are retired in
the order the retired frame asked for them.**

**What is deleted.** At every commit `finish` (layer.rs 401-425) builds a
new map of held rasters with one insert a want, walks the old map, probes
each of its keys in the new one, and drops it [R]. On a Paris zoom that is
50,620 inserts of about 112 bytes into a fresh table of about 7 MB [I],
its allocation, 50,620 probes, and the old table's release, though the
frame already built a map from the same keys to their wants (`index`,
235, filled at 329-346).

**What changes, in `spinext-retain` only.** `held` becomes a pair: the
held frame's wants in request order, each resolved to its raster and
value in place at commit, and that frame's `index`. A request looks its
key up in the frame's `index` (as today), then in the held index, which
gives a position in the held list; a hit keeps that position. A held key
is wanted by the new frame exactly when some request found it held
(329-333, 546-550) [R]. So commit, after its last call that can fail:
marks the positions the frame's hits name; retires every unmarked entry
of the held list, in order; swaps list and index with the frame's; clears
the pair swapped out. A failed or abandoned frame has marked nothing.
`take_all` returns the held list in its order; it and `forget_all` empty
the held index with the list. `len`, `bytes_held`, hits, misses, wants
and `Committed` are as today. Memory: about 3 MB less at a commit's peak
and about 5 MB more between frames [I, the table kept instead of made].

**The order.** design/015 "Release order" keeps the hash map's iteration
order so that the migration matched the builder before it. That order
exists only while the second map does. The new one: **retirees in the
order the retired frame requested them; `take_all` the same.** The order
decides which header slot each next raster takes in `metal`'s pool and
the layout after a compaction; no raster and no pixel. design/015's "Not
known" records that no effect of the order on GPU time was found on a
Paris zoom, and that nothing else was looked at.

**What it costs a hit.** One more load: the held index gives a position,
the list gives the raster. No bench block hits every key.

**Bound: 2.9 ms on `zoom`, 1.4 on `crossing-back-in`** [M, the trace:
the layer's own time in commit, without the renderer's slices under it].
That figure still holds the placed list's second copy, which cpu2's E3
removes and S removes with the list; a forward walk over the held list
and the vector `Committed` returns also remain. So 1.5 to 2.5 ms [G]. It stops building a table, the kind of change
that returned 80 to 110% of its share (q1, q3); changes that kept a table
and searched it differently returned nothing or lost (o2, q4) [M, the
study's section 4].

**Rule, fixed now.** M is built on S and judged against S's commit, 16
runs a side. **Kept if `frame_wall` of `bench-second/paris-1280x800/zoom`
is established at least 1.0 ms less. Dropped if any `frame_wall` row of
`bench-second` or `bench` is established slower twice (D-66). If S is
dropped, M is dropped with it:** without S its saving lies behind the GPU
(Summary), and a saving of `frame_cpu` alone does not pay for a changed
order and an edited frozen test. GPU rows are reported with the pool's
log.

**Survives design/023:** yes [I]: the layer's keys and maps are outside
what design/023 changes.

### Not proposed

**The frame-wide mark (the rest of the study's change 3b).** With M the
probes at retirement are gone without it. What a mark could still skip is
the held lookup at each request: one hash and one probe a shape, under
0.6 ms by the profile [I]. It needs a new public call and a promise from
the caller that no key of the frame equals a held one. Shortening the key
by its frame-wide 40 bytes is a reworked map. Neither is built.

**Change 6, the first preparation.** Its frames are `bench`'s, which no
default path draws since design/017's g7; under the second preparation a
shape is prepared only when refused or clipped, 0 shapes on Paris's steady
frames [M, `gpu-transform-g7.md`]. No `bench-second` row can judge any of
the three, and none helps the frame this doc is for.

| | Changes what behaviour | Kind | Bound [I, the older profile] | Survives 023 |
|---|---|---|---|---|
| 6a. The shift added inside `prepare` | none in output if the sum is formed first, as today's copy forms it; a new public entry in `spinext-core` | deleted copy and allocation | 3.5 ms and part of 2.5, `bench` full redraw | yes |
| 6b. Segments copied once, not to the queue and then to staging | which buffer a flush writes; what releasing a queued fill leaves | reworked copy: step q5's first item, the same in the arena, gave 0 of about 4 [M] | 3.5 | no: it is in the rasterize stage design/023 replaces |
| 6c. Prepared shapes with a witness, not validated again | the renderer no longer checks a fill that carries a witness only `spinext-core`'s preparer can make, as design/018 section 3 did for flat paths | deleted check; h2, its like, gave 0.6 of 1.76 [M] | 2.2 | yes |

6c trusts a value made in this process by the code that would check it.
OQ-79 asks whether a claim carried by a file may be trusted; 6c neither
answers it nor leans on it. Under the second preparation a prepared miss
is validated twice today (layer.rs 630-637, then `renderer.rs`
3751-3753); 6c would remove both, for shapes that number 0 on Paris. It
is the one to take up if the first preparation becomes a default path
again (OQ-82).

**Found in the code, all deleted work, none built here.**

1. `place_figures` computes per shape what is the same for the whole
   frame: the finiteness of M, ‖M‖ with its square root, and, per path
   exponent, the four products of G5 (`spinext-core/src/flat.rs`
   806-868) [R]. Under 0.3 ms [G, 50,620 × about 5 ns]. No behaviour
   changes if the bits are equal: a step under D-83 item 1, after cpu2.
2. With S the raster's id is known when the request returns, so the
   frame's instances could be written in the placing loop and the
   `assemble` pass dropped. That pass is under 0.15 ms on every traced
   frame [M, the trace]: closed.
3. Every raster of a zoom lives one frame, yet gets an id, a pool slot
   and a release of its own (the releases alone 0.5 ms [I]). That is
   design/012's "raster lifetime classes" and what design/023 decides.

Also left: the render call's validation of a frame the layer built (part
of 1.35 ms [I]); skipping it needs a trusted frame across the protected
`Renderer` trait.

### What the traced run decides

| Figure [M, the trace] | `zoom` | `crossing-back-in` | Decides |
|---|---|---|---|
| The placing loop (`place_instances`) | 10.2 | 5.2 | nothing by itself: the window S opens to the GPU |
| Waiting for the GPU | 4.8 | 8.1 | S starts: far more wait than its rule's 2 ms on the frame that judges it |
| The layer's own time in commit | 2.9 | 1.4 | M passes its limit of 1.5 ms, on a build without cpu2 |
| `assemble` | under 0.15 | under 0.15 | closed |

**How M's condition is read.** After S is kept, one more traced run of
`bench-second` on Paris at 1280 × 800 (`run --trace`, level `stage`), on
the tree M would be built on, which holds cpu2 and S: the layer's own
time in commit on `zoom`, less the renderer's slices under it. 1.5 ms or
more: M is built. Less: M is dropped, since the walk that stays is part
of it.

### Amendments

- **design/015.** Summary and "Commit": a miss is rasterized in one
  `rasterize_all` at commit, or, in a streamed frame, when its request
  returns. "The calls": the two new calls; `abandon` on a streamed frame
  retires what the frame obtained, due at once. "Errors" and L4: after a
  failed streamed request or commit the renderer holds the set it held;
  ids, holes and committed GPU work are not undone. "Release order" and
  `take_all`: the retired frame's request order (M).
- **design/017.** "The API": `commit_flat`'s order (uploads, prepared,
  placed) and "`abandon` ... with no renderer call" hold for frames that
  are not streamed. "The demo under the second preparation": steps 4 to 6
  use the streamed calls; the note that the retired list's order follows
  `Key`'s hash lapses with M (the hand-written hash stays).
- **design/018 section 3.** `rasterize_checked`, `release_obtained`.
- **design/019.** T2 is also made by a `rasterize_all` of no fills. A
  group is also closed by a `release_obtained` that empties the queues.
- **`spinext/TRACE.md`.** The flush rows also appear under
  `frame/build/full/place_instances` and `.../place_groups` (a group's
  clip is a request too); the existing rows stay.

**Existing tests that change, each with its smallest edit.**

| Step | File, test | Edit |
|---|---|---|
| fc2 | `spinext-timing/tests/gpu_trace_renderer.rs`, `the_renderers_slices_in_a_run`: the parent of a `flush` (242-247) and the batches required (263-266) | a `flush` may also lie under `place_instances` or `place_groups`; for `bench-second`, `rasterize_all` under `layer_commit` is required and `rasterize_checked_all` is not. A `flush` under `place_instances` is accepted, not required: Tiger at 1280 × 800 makes no early flush (design/019) |
| fc2 | `spinext-metal/tests/gpu_trace_sites.rs`, `rows` (84-104), read by `trace_md_lists_the_renderers_rows` | two more parents, `frame/build/full/place_instances` and `.../place_groups`, with the flush sites |
| fc4 | `spinext-timing/src/demo/frame_oracle.rs`, the frozen builder: `OracleCache` (183-184), its `take_all` (197-202), the stale list in `full` (545-549), the module's header | the cache also keeps the last frame's keys in request order; both lists follow it |

No other existing test is edited: `layer_model.rs` compares retirees as
sets (1123-1130), and `trace/tests/names.rs` reads `TRACE.md` [R].

### Steps

Each ends with `scripts/presubmit.sh` green and the GPU suites with
`SPINEXT_REQUIRE_METAL=1`; tests come from an agent other than the
builder. One side branch off `spinext` (D-83 item 3), merged only when
this design is approved and the rules keep the steps.

| Step | What | Needs | Must pass |
|---|---|---|---|
| fc1-t | The streamed model tests, committed ignored | nothing | compile against fc1's signatures |
| fc1 | The two trait methods; `request_streamed`, `commit_streamed`; `metal`'s overrides | fc1-t | fc1-t; every existing test unedited |
| fc2-t | Demo equality and failure tests | fc1 | pass against a test-only copy of today's second pass |
| fc2 | The demo's second pass streamed; `TRACE.md`; the judged timing | fc2-t | fc2-t; the two edits above; S's rule |
| fc4-t | M's tests; the oracle's edit | S kept; the second traced run at 1.5 ms or more | pass on the new order, fail on the old |
| fc4 | M; the judged timing against fc2 | fc4-t | fc4-t; M's rule |

**Predictions, each false as stated.** P1: `crossing-back-in`
`frame_wall` 2.7 to 4.2 ms below its own side A; false under 2.0. P2:
steady `zoom` `frame_wall` between 1.1 less and equal; false if
established slower. P3: for a waiting caller, a frame without prepared
misses and without an upload has today's `FlushLog`, `PoolLog` and arena
log under S; false at the first difference. P4: M takes 1.5 to 2.5 ms off
`zoom`'s `frame_cpu` [G] and at least 1.0 off its `frame_wall`; false
under 1.0. P5: under
M every frame's pixels and `FrameLog` are today's; `PoolLog` differs.

## Portability notes

Core-portable: the layer's streamed contract and M's storage
(`spinext-retain` stays on `spinext-core` and `std` only), and the two
trait methods. Spinext's: the triggers, sets and queues in
`spinext-metal`. Nothing enters Shapeland's renderer abstraction; Forma
is not touched. S's gain rests on three things observed on one Apple GPU
under Metal: a commit that is cheap and not waited for, a GPU that starts
at the commit, and a clock that follows the load. On Vulkan an early
flush is a queue submit of its own; whether it overlaps as well, and what
the extra wake-ups cost a phone, is not known (D-103). S adds no
dispatch.

## Testing plan

- **S, model** (`spinext-retain/tests/flat_layer_streamed.rs`, seeded,
  against a shadow and the fake renderer of `flat_layer.rs`): streamed
  requests (hit, placed, prepared, with an upload, a key twice), a frame
  with no request ended by each commit, failures scripted at the closure,
  the upload, the fill and the commit, `abandon`, `take_all` and
  `forget_all` mid-frame. Invariants: N1 each miss reached the renderer
  before its request returned, uploads before the fill that names them,
  in request order; N2 after any failure the layer equals its state
  before the frame and the renderer holds the set it held, after exactly
  one `release_obtained`; N3 after `abandon` the obtained are retirees
  due at once, each released once; N4 the same sequence through
  `request_with` and `commit_flat` gives the same hits, misses, wants and
  retirees, and equal raster values; N5 a call of the other kind on a
  frame holding a request panics, and an empty frame takes either commit.
  Mutations each shown failing: the unwinding skips flats; `abandon`
  drops without retiring; the fill before its upload; the final
  `rasterize_all` left out (seen on `metal` by the early count).
- **S, `metal`** (new GPU test files): `release_obtained` of n queued
  fills rebuilds the open chains once (`Hooks::tracker_rebuilds()`) and
  leaves the queues, slots and records as n `release` calls do; after a
  frame that failed behind an early flush, and after one whose group only
  deferred, the group is closed with its deferrals counted, the next
  frame's first early flush writes set 0, no wait is counted, and its
  pixels equal `cpu`'s. A trace test on a forced small capacity requires
  a `flush` under `place_instances`.
- **S, demo** (fc2-t): today's second pass frozen as test-only code;
  over the scripted views of every `bench-second` kind, a view that culls
  every instance, and seeded mixes: `Built` and `SecondBuilt` equal field
  by field, pixels equal on `cpu`, `simd` and `metal` (R46), ids and
  `metal`'s logs equal on frames without prepared misses or uploads.
  `a_failed_streamed_frame_leaves_the_stage`: after a failing
  `build_frame_second` the renderer holds the set it held, flats
  included (mutation: the releases in `build_second` left out).
- **M** (fc4-t): request order pinned for retirees and `take_all`; a hit
  after `take_all` or `forget_all` shown impossible (mutation: the held
  index left filled); `layer_model.rs` and the `flat_layer*` files
  unedited; `allocation.rs` extended: a commit of a frame no larger than
  the last allocates no map.

## Alternatives considered

- **A cap on flushes in flight, or a first cut before a full chain**
  (design/019's alternatives): they feed the GPU sooner than T1, at the
  price of logs that follow GPU timing or of one more chain a frame
  (0.22 to 0.26 ms of GPU [M, design/019]) and a fifth early set. Every
  known Paris frame has three chains or more, so T1 is taken first; what
  S leaves is OQ-81.
- **Slices through the batch calls**: spend the four early sets (above).
- **Streaming only once the frame cannot fail** (a first pass that
  checks every instance): a second loop, which is what cost h3.
- **Undo by one `release` a raster**: quadratic in the queue (above).
- **`abandon(r)`**: changes every caller and test of `abandon`; retiring
  due at once does the same with none.
- **M beside S, or judged on `frame_cpu`**: its saving does not reach the
  frame without S (Summary).
- **M with the hash order kept**: needs the second map built, which is
  the work M deletes. **M only for the second preparation**: two ways of
  holding rasters in one layer, to spare one test module's edit.
- **Placing on a second thread**: at most 3 ms [I, the study] against
  h3's record.

## Open questions introduced

- **OQ-81 — How the GPU is fed when shapes arrive slower than it
  rasterizes them.** What is left of OQ-44 after S: a cap on flushes in
  flight, or a first cut before a full chain. Taken up from fc2's report,
  and at once if S falls short of its rule.
- **OQ-82 — Whether the first preparation stays a path worth tuning.**
  It decides 6a and 6c. Today it draws `bench`, refused shapes and clipped
  ones.

## Questions for the owner

**Q1. Send shapes to the GPU while the frame is still being laid out
(S)?** Gain: on a zoomed-in Paris frame the CPU waits 8.1 of 19.3 ms for
the GPU, which got its first work 7.4 ms in [M]; up to 6.3 ms of that
wait can go, 3 to 4 expected. A steady zoom: at most 1.1 of 25.3 ms.
(a) Yes, on a side branch; kept only if the zoomed-in frame gets 2 ms
shorter and no frame of the group gets slower (pick). (b) No; then Q3's
item is not built either.

**Q2. What may be left behind when a frame fails half-way?** No gain in
ms; it is the price of Q1. (a) Nothing the frame made is kept; GPU work
already started for it is thrown away (pick). (b) Send nothing until a
first pass has shown the frame cannot fail: a second pass over every
shape, the kind of change that made steady frames 0.8 to 0.9 ms slower
before [M, step h3].

**Q3. After Q1's item, stop building a second lookup table each frame
(M)?** Gain: that work is 2.9 of a steady zoom's 25.5 ms today [M]; 1.5
to 2.5 ms expected off the CPU, kept only if the frame gets 1 ms shorter.
Its price: shapes no longer drawn are released in the order they were
drawn, not in a hash table's accidental order. Nothing visible changes;
one frozen test builder and two design docs state the old order. (a) Yes,
everywhere (pick). (b) Only under the default way of preparing shapes,
with two kinds of bookkeeping side by side. (c) No.

**Q4. Build the three leftovers of the older way of preparing shapes (6a
to 6c)?** Gain: none on any frame the demo draws by default; 2.2 to 3.5
ms each on the old `bench` redraw of 56.5 ms, by an old profile, not
measured. (a) None now (pick). (b) "Trusted prepared shapes" only. (c)
All three.

## What approval covers

The picks above (or the owner's answers); steps fc1-t to fc4 with their
rules and tests; the amendments as listed; the edits of existing tests
in the table under "Amendments" (two test functions for S, one frozen
builder for M), and no other. It does not cover: the `Renderer`
trait, `SPEC.md`, `COUNTERS.md`, the conformance API, any other existing
test, the first preparation's path, the frame-wide mark, change 6, or a
new flush trigger. A step that needs one of these stops and asks.

## Not known

- What is left of the layer's 2.9 ms in commit once cpu2 and S are in:
  the second traced run.
- What the call a shape costs the loop, and whether the GPU slows
  between chains: fc2's timing.
- Where in the loop the first chain closes: no slice shows the culled
  steps.
- Whether a frame streamed with prepared misses (deep views) keeps every
  log a test pins: fc2-t names each before the build.
- Whether a cold crossing after another copies the arena more often
  under S, and what that costs: fc2's crossing rows.
- Whether M reaches `frame_wall` once S is in: inferred, not run.
- Whether request-order release moves GPU time through the pool's
  layout: fc4's GPU rows.
- Any of this on another GPU, or on Vulkan.
