# Tidy-ups to approved design documents

Applied 2026-12-20 with the owner's approval (D-88): all 26, as worded
below. "Current" is each design's text before that.

One list for the owner's approval. Each entry: where it is, the current
text quoted exactly, why it is outdated (the later source), a proposed
replacement, and a size: **wording** (no meaning changes) or
**meaning** (a number or a rule changes). Line numbers are those of the
`spinext` worktree at `f2c5e8f`.

Checks on the brief's known items:

- Item 1 (design/016, design/011 "held"): found, two places.
- Item 2 (design/015's table of design/014's open points): found.
- Item 3 (design/012, 2n and 0.6 MB): found. 0.82 MB is 8 bytes × the
  102,113 segments Line stores at level 2
  (`spinext/reports/second-preparation.md`, "Segments" table, line 68);
  design/017's first draft states the same figure (commit history of
  `design/017-spinext-gpu-transform.md`, "Not known").
- Item 4 (design/013, levels a factor of 4 apart): found (013:353-354).
  The brief's premise is only partly right: design/012 does not say
  "powers of two". Its "Levels" paragraph (012:491-494) itself argues for
  levels "a factor of 4 apart". Powers of two come from D-85 item 5 (the
  answer to design/017's Q5, with hysteresis down to a quarter) and the
  timing units (`spinext-timing/src/workloads/flat.rs` 10, 72;
  `spinext-testkit/src/flat.rs` 1585). `spinext-core/src/flat.rs` and
  `spinext-retain` take any positive level and choose none. Entry 012-4
  below is optional for that reason.
- Item 5 (a) tl6: design/014 does not contradict tl6 (tl6's brief
  quotes 014's rule, and D-81 calls the change "within that rule"). Its
  text just doesn't state the rule tl6 built, and it leaves the poll's
  cost as not known. Entries 014-1 to 014-3 add both.
- Item 5 (b) and (c), the 2^21 cut and D-84: they bear on design/007
  (and on design/012:468). design/014 has no sentence on chains or
  dispatch counts. design/007 already states the 2^21 cut (007:252-256),
  but its Summary, Goal 3, Rules and Rasterize conclusion still say "one
  chain" or "a constant of the code path".
- Item 5 (d), the reorder: neither design/007 nor design/014 mentions
  it. It is design/015's step rl5 (D-80, D-82), so it is listed under
  design/015.
- Found alongside: design/007's "Waits outside a frame" (design/014:469
  says it is amended after tl5 with the owner's yes, and tl5 is built:
  PROGRESS 2026-12-18 19:48); design/013:347-349 (`release()` waits);
  and design/015's sentences on the hold of tl4 and tl5 (D-73).

Counts: design/007 8, design/012 4, design/013 2, design/014 3,
design/015 7, design/016 2; 26 in all (22 meaning, 4 wording).

---

## design/007-spinext-metal-performance.md

### 007-1, lines 25-27 (Summary, change 1). Size: meaning

Current:
> 1. **A frame is one command buffer** holding a fixed number of compute
>    passes, whatever the scene: the rasterizing of every fill that is
>    new this frame, then place, sort, segment and composite.

Why: `plan_flush` (`spinext-metal/src/renderer.rs` 707-745) cuts the
queue into chains of at most 2^21 pieces of bound. A fill over that
capacity is rasterized in chunks, in command buffers of its own
(`renderer.rs` 1803-1836; this document's own 252-256). D-84 gives the
rule for what the dispatch count may depend on.

Proposed:
> 1. **A frame is one command buffer** holding a fixed number of compute
>    passes per rasterize chain, with one chain per 2^21 pieces of the
>    frame's bound on pieces (D-84): the rasterizing of every fill that
>    is new this frame, then place, sort, segment and composite. A fill
>    whose own bound exceeds 2^21 pieces is rasterized in chunks, in
>    command buffers of its own.

### 007-2, lines 29-32 (Summary, change 2). Size: meaning

Current:
> The next frame
>    rasterizes the whole queue with one emit, one sort and one reduce,
>    the fill's index in the top bits of the piece key, and writes the
>    rasters straight into the raster pool on the GPU.

Why: same as 007-1 (`plan_flush`, `renderer.rs` 707-745; D-84).

Proposed:
> The next frame
>    rasterizes the queue in chains of at most 2^21 pieces of bound,
>    each with one emit, one sort and one reduce, the fill's index in
>    the top bits of the piece key, and writes the rasters straight into
>    the raster pool on the GPU.

### 007-3, lines 98-101 (Goal 3). Size: meaning

Current:
> 3. **Structure:** per frame, a fixed number of command buffers (one),
>    compute passes and buffer allocations (none in the steady state),
>    independent of the number of fills, instances, groups and keys.
>    CPU work per frame is one pass over the frame's tables.

Why: D-84 (2026-12-19) replaces the D-28-era bar ("counts must not scale
with the number of fills, instances or keys") with its own rule, and
says that rule "describes today's renderer too, whose chains follow the
exact piece count". The chunked path adds command buffers (007-1).

Proposed:
> 3. **Structure:** per frame, one command buffer (and more only for a
>    fill over the sort's capacity), no buffer allocation in the steady
>    state, and a fixed number of compute passes and dispatches per
>    batch. The number of batches is the frame's bound on pieces divided
>    by the sort's capacity (2^21 keys). Nothing else may make the
>    dispatch count depend on the number of fills, paths, segments,
>    instances, groups or keys (D-84). CPU work per frame is one pass
>    over the frame's tables.

### 007-4, lines 146-148 (Rules every stage obeys, conclusion). Size: meaning

Current:
> **Conclusion: counts of GPU and CPU operations may depend on the
> frame's shape only through data, never through the number of
> commands.**

Why: D-84; the number of chains follows the frame's bound on pieces
(`renderer.rs` 707-745).

Proposed:
> **Conclusion: counts of GPU and CPU operations may depend on the
> frame's shape only through data and through the frame's bound on
> pieces, which sets the number of rasterize chains (D-84).**

### 007-5, lines 151-154 (rule 2). Size: meaning

Current:
> 2. The number of compute passes and dispatches of a frame is a
>    constant of the code path taken, not of the scene. A stage that
>    needs to treat fills, instances or tiles separately does so with
>    one thread per item and an index in the data.

Why: D-84's agreed wording; design/017 (Draft), "Not known", also
records the conflict with rule 2.

Proposed:
> 2. Dispatches per batch are a fixed number. The number of batches is
>    the frame's bound on pieces divided by the sort's capacity (2^21
>    keys). Nothing else may make the dispatch count depend on the
>    number of fills, paths or segments; a loose bound is a cost to be
>    measured and stated, not a violation (D-84). A stage that needs to
>    treat fills, instances or tiles separately does so with one thread
>    per item and an index in the data.

### 007-6, lines 187-190 (Rasterize, conclusion). Size: meaning

Current:
> **Conclusion: all fills queued for a frame are rasterized by one
> chain of about 20 dispatches plus one sort, with the fill's index
> leading the piece key; the rasters land in the pool at positions the
> GPU computes; neither the flush nor the frame reads anything back.**

Why: `plan_flush` (`renderer.rs` 707-745); this document's own
"Bounds and chunks" (252-256); D-84.

Proposed:
> **Conclusion: the fills queued for a frame are rasterized in chains
> of about 20 dispatches plus one sort, one chain per 2^21 pieces of
> bound, with the fill's index leading the piece key; the rasters land
> in the pool at positions the GPU computes; neither the flush nor the
> frame reads anything back.**

### 007-7, lines 198-199 (Deferred). Size: meaning

Current:
> `raster_value()` and `release()` of a queued fill first
> flush the queue in a command buffer of its own; only tests do that.

Why: D-71 and design/014 Q1 (b): releasing a queued fill drops it from
the queue. The code at `renderer.rs` 2855-2869 drops it; `raster_value`
still flushes (2875-2879).

Proposed:
> `raster_value()` of a queued fill first flushes the
> queue in a command buffer of its own; only tests do that. `release()`
> of a queued fill drops it from the queue (design/014, D-71).

### 007-8, lines 201-216 (Waits outside a frame). Size: meaning

Current:
> *Waits outside a frame.* `raster_value()` and `release()` of any
> raster wait for every flush still outstanding, a frame that carried
> one included, and then read back the headers and entry counts those
> flushes wrote and the pool's state (`GpuPool::learn`):
> `raster_value()` to read the raster, `release()` so that the
> released raster's size counts toward compaction (Q4). A render with
> queued fills waits likewise for an earlier flush still outstanding
> before it rewrites the staging buffers, of which there is one set.
> So a caller that releases a raster or queues a fill every frame
> blocks the CPU on the previous frame's GPU work at that call; this
> design builds those waits. D-37 item 1 decides that `release()` and
> a render with queued fills must not block (staging double-buffered,
> a release recorded and folded in when the raster's size is next
> learned, a queued fill released by dropping it from the queue); that
> is built in the design that follows S4, from a measurement of what
> the wait costs.

Why: design/014 was built through tl5 (D-73; PROGRESS 2026-12-18 18:44
and 19:48) and tl6 (D-81; `65cb67e`). design/014:469-470 itself says:
"design/007's "Waits outside a frame" is amended to match after tl5,
with the owner's yes." The code is at `renderer.rs` 2843-2879.

Proposed:
> *Waits outside a frame* (design/014). `release()` never waits and
> never commits: a queued fill is dropped from the queue; a held
> raster whose size is learned is folded at once, and one not yet
> learned is folded once the flush that wrote it has completed. A
> release polls the timeline only when a release is pending or the
> raster is held and not learned (D-71, D-81). `raster_value()` waits
> until the later of the raster's ready-at and the pool's layout value,
> not for later flushes (D-72). A render with queued fills writes them
> into one of two staging sets and waits only when both are busy. A
> compacting flush makes one counted wait for the held rasters not yet
> learned and the pending releases (design/014 Q2 (a), D-72).

---

## design/012-spinext-retention.md

### 012-1, lines 467-468 (Topic 2, option A). Size: meaning

Current:
> one dispatch per
> batch whatever the fill count (D-28's rule).

Why: D-84 (2026-12-19) replaces D-28's bar for GPU work: "Dispatches per
batch are a fixed number. The number of batches is the frame's bound on
pieces divided by the sort's capacity."

Proposed:
> a fixed number of
> dispatches per batch whatever the fill count, the number of batches
> following the frame's bound on pieces (D-84's rule).

### 012-2, lines 483-484 (Topic 2, cost of A). Size: meaning

Current:
> keeping 8
> bytes per stored point, about 0.6 MB per level of Line [I].

Why: Line stores 102,113 segments at level 2
(`spinext/reports/second-preparation.md`, "Segments", line 68), so 8
bytes each is 0.82 MB. design/017's first draft ("Not known") made the
same correction. (The report counts segments. Stored points equal
segments plus one per subpath, so the figure holds to two digits.)

Proposed:
> keeping 8
> bytes per stored point, about 0.82 MB for Line at level 2 (102,113
> stored segments [M, second-preparation.md "Segments"]).

### 012-3, lines 499-500 (What the CPU no longer sees). Size: meaning

Current:
> the piece bound, from the stored segment count n and the sum
> of |Δx| + |Δy|, times ‖M‖, plus 2n [I];

Why: today's per-segment piece count is crossed_y + crossed_x + 1
(`spinext-metal/src/renderer.rs` 2597-2598). A bound computed without
the phase therefore needs 3n: a short segment can cross one vertical
and one horizontal pixel line wherever it lies. There is also a
⌈n/16⌉ term from the rounding. Sources: design/017 (Draft), "Sizes
without a readback", lines 380-390, and "Not known", line 1225
(""plus 2n" is 3n"); D-85 item 4 adopts that bound P.

Proposed:
> the piece bound, from the stored segment count n and the sum
> of |Δx| + |Δy|, times ‖M‖, plus ⌈n/16⌉ + 3n (a segment of any length
> may cross one vertical and one horizontal pixel line) [I];

### 012-4, lines 491-494 (Levels). Size: wording (optional)

Current:
> **Levels.** R19's count is ⌈√(c·m)⌉ with m linear in scale, so a level 4
> times the scale in use carries at most about twice the segments, and
> levels a factor of 4 apart cover every scale at that cost [I, R19;
> OQ-31].

Why: D-85 item 5 picks levels that are powers of two, with hysteresis,
per layer. design/017 (Draft), "Levels in the layer", lines 467-476,
says a level serves down to a quarter of itself and cites this
paragraph. The cost argument stands; only "levels a factor of 4 apart"
points at the option D-85 set aside (Q5 (c), powers of four).

Proposed:
> **Levels.** R19's count is ⌈√(c·m)⌉ with m linear in scale, so a level 4
> times the scale in use carries at most about twice the segments, and
> a power-of-two level kept until the scale falls to a quarter of it
> covers every scale at that cost [I, R19; OQ-31; D-85 item 5].

---

## design/013-spinext-demo.md

### 013-1, lines 352-354 (What design/012 changes, item 3). Size: meaning

Current:
> rotation needing no new level and zoom one per
> factor of 4;

Why: D-85 item 5 (powers of two with hysteresis). design/017 (Draft),
"Levels in the layer": the level becomes finer when the frame's largest
‖M‖_F exceeds it, and coarser only when that norm is at most a quarter
of it. The timing units use powers of two (`spinext-timing/src/
workloads/flat.rs` 10, 72). design/017's first draft named this
sentence ("design/013 assumed levels a factor of 4 apart").

Proposed:
> rotation needing no new level and zoom a new one
> per factor of 2 in one direction (levels are powers of two, each kept
> until the scale falls to a quarter of it, D-85);

### 013-2, lines 347-349 (below the interactions table). Size: meaning

Current:
> `release()` also waits for every committed flush (design/012). What
> design/012's pieces change, in its order: (1) the timeline removes that
> wait;

Why: design/014's tl4 is built (D-73; PROGRESS 2026-12-18 18:44).
`release` "Never waits and never commits" (`spinext-metal/src/
renderer.rs` 2843-2844). Note: the section title says "today". Pieces 1
to 3 are now built, so the section is a dated snapshot throughout. This
entry fixes only the one sentence that is false of the code.

Proposed:
> What design/012's pieces change, in its order: (1) the timeline:
> `release()` never waits for a flush (design/014);

---

## design/014-spinext-timeline.md

### 014-1, lines 241-246 (Release, fold and reuse, conclusion). Size: meaning

Current:
> **Conclusion: `release` maps the id to `RELEASED` at once, as today
> (`renderer.rs` 2588); drops a queued fill from the queue; folds a held
> raster at once when its size is known or learnable without waiting;
> otherwise records it as pending. Pending releases fold at the next
> `release`, `raster_value` or `flush()`, and before a compaction is
> encoded.**

Why: step tl6 (D-81 item 2, `spinext/steps/tl6.md`, commit `65cb67e`).
A release polls, learns and folds only when the pool holds a pending
release or the raster released is held and unlearned
(`GpuPool::release_learns`, `batch.rs` 918-920, 1220-1223;
`renderer.rs` 2843-2869). This is within the text, but the text does not
state it. Without the rule, each release made while a command buffer is
in flight paid about 0.55 µs
(`spinext/reports/retention-layer.md`, "Why").

Proposed:
> **Conclusion: `release` maps the id to `RELEASED` at once, as today
> (`renderer.rs` 2588); drops a queued fill from the queue; folds a held
> raster at once when its size is known or learnable without waiting;
> otherwise records it as pending. Pending releases fold at the next
> `release`, `raster_value` or `flush()`, and before a compaction is
> encoded. A release polls the timeline, learns and folds only when a
> release is pending or the raster released is held and not learned;
> otherwise it touches neither the timeline nor the command buffers
> (D-81).**

### 014-2, line 467 (Steps table, after tl5). Size: meaning

Current (the last row; nothing follows it):
> | tl5 | Second staging set | changes when the CPU waits; buffers only where it waited | existing tests; new: queued fills after an unwaited flushing frame make no wait; both sets busy makes one |

Why: tl6 was approved by D-81 item 2 and built (`65cb67e`, PROGRESS
2026-12-19 07:35). The table ends at tl5. (The Status line's "steps tl0
to tl5 with tl3a" is the approval record; whether to name D-81 there is
the owner's call.)

Proposed: keep the tl5 row and add after it:
> | tl6 | `release` polls, learns and folds only with a pending release or a held, unlearned raster (D-81) | changes when the CPU polls; no wait added or removed | every existing test unedited; a unit test of the rule |

### 014-3, line 620 (Not known). Size: meaning

Current:
> - What polling `status()` costs per query (not measured).

Why: `spinext/reports/retention-layer.md`, "rl5 as a reorder", "Why"
(lines 152-158). A release made while a command buffer is in flight
costs about 0.55 µs more than one made when none is (0.54 to 0.58 µs at
three sizes), D-81 item 2.

Proposed:
> - What polling `status()` costs per query: about 0.55 µs a release
>   made while a command buffer is in flight [I from three sizes,
>   retention-layer.md "rl5 as a reorder"]; other queries not measured.

---

## design/015-spinext-retention-layer.md

### 015-1, lines 28-30 (Summary). Size: meaning

Current:
> It does not end the hold
> on design/014's tl4 and tl5 (D-61): the demo still waits for each
> frame.

Why: D-73 lifted the hold on tl4 and tl5 because the retention layer
was built and the demo was on it. Both steps are built (PROGRESS
2026-12-18 18:44, 19:48).

Proposed:
> With the layer built and
> the demo on it, design/014's tl4 and tl5 go ahead (D-73), though the
> demo still waits for each frame.

### 015-2, lines 343-350 (Release timing). Size: meaning

Current:
> Under today's renderer (tl4 held), `release` waits for
> every committed flush (`renderer.rs` 2575-2590), so (b) would block on
> the frame being built when its render has joined a flush [I, as
> design/014 "What to measure" reads it for the churn block]; (a) makes
> the layer's own releases wait only for flushes committed after the
> tag, and the demo, which waits for each frame before releasing
> (`demo/window.rs` 616-625), releases the same ids in the same order at
> the same point.

Why: tl4 is built (D-73). `release` "Never waits and never commits"
(`spinext-metal/src/renderer.rs` 2843-2844). The demo's release after
the wait is now at `demo/window.rs` 618-625.

Proposed:
> Under design/014's tl4 `release` never waits (`renderer.rs`
> 2843-2869), so neither (a) nor (b) blocks; (a) releases a retiree
> once the frame that last named it has completed, and the demo, which
> waits for each frame before releasing (`demo/window.rs` 618-625),
> releases the same ids in the same order at the same point.

### 015-3, lines 352-358 (What it needs from tl4 and tl5). Size: meaning

Current:
> **What it needs from tl4 and tl5.** From tl4: `release` that never
> waits; then `release_due` may run right after the render is issued,
> and step rl5 moves the demo there. From tl5: nothing directly; a
> caller that queues the next frame's misses while the last flush runs
> gains from it. While they are held the layer runs as above; the demo
> keeps waiting, so the layer does not by itself make the caller D-61
> waits for.

Why: tl4 and tl5 are built (D-73). rl5 was built as D-80's reorder (the
demo releasing `Built::stale` before the wait, `c27f34a`). It was then
reverted (`d1d957f`) and left out under D-82. Since the demo waits for
each frame it gains nothing, and it costs about 2% of CPU time on
Paris 2048² deep-zoom (`spinext/reports/retention-layer.md`, "The
reorder again, after tl6").

Proposed:
> **What it needs from tl4 and tl5.** From tl4: `release` that never
> waits; with it a frame's retirees may be released right after its
> render is issued (step rl5). The demo waits for each frame, so that
> move gains it nothing and costs about 2% of CPU time on Paris 2048²
> deep-zoom; it stays out until a caller does not wait per frame
> (D-82). From tl5: nothing directly; a caller that queues the next
> frame's misses while the last flush runs gains from it.

### 015-4, lines 374-380 (heading and conclusion of the open points). Size: wording

Current:
> ### The five open points on design/014
>
> **Conclusion: the layer needs no particular outcome of any of the
> five; two of them (gap 1, gap 2) must be settled before tl4, and the
> layer's tests exercise the cases they describe.** Each is a proposal
> the owner has not decided (`spinext/PROGRESS.md` 2026-12-18 03:10,
> 03:25, 04:13, 04:45, 05:08).

Why: all five were decided before tl4: gap 1 by D-71; gap 2, gap 3 and
the lists of values by D-72 (design/014 approved as amended, PROGRESS
2026-12-18 15:21); the value type's methods by D-67.

Proposed:
> ### Five points of design/014 the layer touches
>
> **Conclusion: the layer needs no particular outcome of any of the
> five; the owner settled all five in design/014's amendment before tl4
> (D-67, D-71, D-72), and the layer's tests exercise the cases they
> describe.**

### 015-5, lines 384-388 (the table's rows). Size: meaning

Current:
> | Gap 1: releasing a queued fill can be forced to wait (Q1 (a) with Q2, Q3) | it retires only rasters a committed and issued frame named, whose fills that render flushed; a queued fill is released only by `take_all` after a failed render | either outcome (defer, or a stated wait) is acceptable; with "defer", `release_due`'s "never waits" holds in every case |
> | Gap 2: a pending release across a compaction | a Paris zoom frame retires 50,620 rasters, which under tl4 are pending while the compacting flush runs: the layer's workload is where it shows | settled before tl4 by either amendment; the layer's GPU test (rl2-t) includes this sequence |
> | Gap 3: `ready_at` omits the layout value (`renderer.rs` 1347-1354; `gpu_timeline.rs` 176-177) | it reads no raster on the CPU; `ready_at` would only be a scheduling hint (a frame naming a raster needs no CPU wait: the GPU orders it) | none; if `ready_at` comes to include the layout value, a later fallback (piece 4) keeps the old raster slightly longer |
> | Lists of values where one wait per pending command buffer is counted (tl2's departure) | it counts no wait itself | none: the equality tests compare two paths on the same renderer build |
> | The value type's extra methods (`ZERO`, `next`) | needs `Ord`, `Copy`, `Default` | none; the move to `spinext-core` carries whatever surface the owner keeps |

Why: D-71 (a queued fill's release drops it); D-72 (pending releases
settled before a compaction is encoded, in the compacting flush's one
counted wait; `ready_at` the later of the writer's value and the layout
value, step tl3a; the text matching tl1 to tl3's lists of values); D-67
(`TimelineValue::new(u64)` public; `ZERO`, `next`, `get` stay public).
The gap 2 test `gpu_gap2_releases_across_a_compaction` runs (D-82).

Proposed (the middle column unchanged except where noted):
> | Gap 1: releasing a queued fill | it retires only rasters a committed and issued frame named, whose fills that render flushed; a queued fill is released only by `take_all` after a failed render | settled (D-71): the release drops the fill from the queue and submits nothing, so `release_due`'s "never waits" holds in every case |
> | Gap 2: a pending release across a compaction | a Paris zoom frame retires 50,620 rasters, which under tl4 are pending while the compacting flush runs: the layer's workload is where it shows | settled (D-72): pending releases are settled before a compaction is encoded, in the compacting flush's one counted wait; the layer's GPU test (rl2-t, `gpu_gap2_releases_across_a_compaction`) runs this sequence |
> | Gap 3: `ready_at` and the layout value | it reads no raster on the CPU; `ready_at` is only a scheduling hint (a frame naming a raster needs no CPU wait: the GPU orders it) | settled (D-72, step tl3a): `ready_at` is the later of the writer's value and the layout value, so a later fallback (piece 4) keeps the old raster slightly longer after a compaction |
> | Lists of values where one wait per pending command buffer is counted (tl2's departure) | it counts no wait itself | settled (D-72): design/014 states the lists tl1 to tl3 built |
> | The value type's methods | needs `Ord`, `Copy`, `Default` | settled (D-67): `TimelineValue::new(u64)` is public in `spinext-core`; `ZERO`, `next` and `get` stay public |

### 015-6, lines 450-451 (Steps, conclusion). Size: meaning

Current:
> rl5
> changes when the CPU waits and is held with tl4.**

Why: tl4 is built (D-73). rl5 was built as D-80's reorder and reverted;
it stays out while the demo waits for each frame (D-82).

Proposed:
> rl5
> changes when the CPU waits and stays out while every caller waits for
> each frame (D-82).**

### 015-7, line 467 (Steps table, rl5). Size: meaning

Current:
> | rl5 | the demo calls `release_due` right after `render_in_place` | changes when the CPU waits | tl4 approved and built | existing tests; rl2-t's gap 2 case |

Why: D-80 chose option A (the existing release of `Built::stale` moved
before the wait, in the demo's window and the bench blocks), not
`release_due`. D-82 keeps it out: `git cherry-pick c27f34a` on
`spinext` applies it. Its low cost needs tl6 (`65cb67e`), and the gap 2
test runs without it.

Proposed:
> | rl5 | the caller releases a frame's retirees right after `render_in_place` (the demo: `Built::stale` before the wait, D-80); out while the demo waits for each frame (D-82), applied by `git cherry-pick c27f34a` | changes when the CPU waits | tl4 and tl6 built | existing tests; rl2-t's gap 2 case |

---

## design/016-spinext-second-preparation.md

### 016-1, lines 433-437 (design/011). Size: wording

Current:
> **design/011.** It restructures `prepare` into passes with a reusable
> `Preparer` (design/011 "Step rs1") and is held (D-52). The two meet at
> R19's evaluation: rs1 makes `flatten_quad` and `flatten_cubic` take n,
> which this piece's extraction also does. Whichever lands second uses
> the other's functions; neither changes `prepare`'s bits.

Why: D-63 (2026-12-18) approved design/011 and ended D-52's hold. rs1
was committed (`e4d3abf`, 2026-12-18 10:14) and kept (D-66) before
design/016's approval (D-74). rs1 added `flatten_quad_n` and
`flatten_cubic_n` (`spinext-core/src/prepare.rs` 333, and
`flatten_cubic_n` below it). `flatten` calls them
(`spinext-core/src/flat.rs` 20, 411, 419). No rule of design/016
changes.

Proposed:
> **design/011.** It restructures `prepare` into passes with a reusable
> `Preparer` (design/011 "Step rs1"; approved, D-63). The two meet at
> R19's evaluation: rs1's `flatten_quad_n` and `flatten_cubic_n` take n,
> and `flatten` calls them; neither changes `prepare`'s bits.

### 016-2, lines 591-592 (Q5, option b). Size: wording

Current:
> (b) A copy in `flat.rs`: no edit to `prepare.rs` while
> design/011 is held, two copies to keep equal.

Why: as 016-1 (D-63, D-66). The rejected option's rationale cites a
hold that had already ended when the design was approved (D-74).

Proposed:
> (b) A copy in `flat.rs`: no edit to `prepare.rs`, two
> copies to keep equal.
