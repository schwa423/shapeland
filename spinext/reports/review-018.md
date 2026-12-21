# Review of design/018 (Draft): the level crossing under the second preparation (r018)

Reviewer's pass under D-83 item 3, before a side-branch build. Read
only; no cargo, no GPU, no timing. Code as merged in this worktree
(`spinext/crates/`, at `ffa610b`, crates as `8e860d1`). Line numbers
are this tree's.

Counts: 2 blocks the build, 10 must fix before approval, 7 notes.

## Findings

### Blocks the build

**1. Section 3 / step h2: `commit_flat` "calls the two new methods"
cannot carry today's unchecked `Make::Placed`, and the existing layer
tests then fail.** The draft keeps `Make::Placed` and adds
`Make::PlacedChecked`, yet has `commit_flat` call
`rasterize_checked_all`, which takes `CheckedPlaced` only. To turn an
unchecked placement into one, the layer would have to run
`validate_placed`, and (a) for a `FlatRef::Held` it has no figures by
id, only n (`layer.rs` 191-193; the flat map is keyed by (path, level),
45); (b) the existing tests place with `UNIT`, A = 2^39·I, under the
comment "The layer does not look at a `Placed`" (`flat_layer.rs`
187-191). `flatten` scales the half-extent to 2^28 ≤ h·2^(−e) < 2^29
(`core/flat.rs` 357-381), so a real path has Q ≥ 2^28 on one axis, and
`rows_fit` needs 2^39·Q + 2^38 < 2^63 (`core/flat.rs` 846-854): UNIT is
refused for every non-degenerate path. `flat_hits_and_misses` (its one
batch, `flat_layer.rs` 445), `level_change_retires_flats` (476) and
`failed_commit_flat_unwinds` (513) would fail, against "no existing
test edited". Splitting into two renderer calls instead breaks the one
batch that 445 asserts and the "none retained" contract across the
frame. **Fix**: state that `commit_flat` calls `rasterize_checked_all`
only when every placed miss of the frame is checked, else
`rasterize_placed_all` of all of them (checked ones unwrapped by
`placed()`), one batch in request order either way; test both.

**2. Section 2(a): `set_levels_kept(1)` while a kept level is held is
undefined, and as written leaks.** With levels kept 1 "the rule and
every count are today's", so the kept map is never consulted and never
retired (`finish` today retires only the current map, `layer.rs`
343-354); its flats stay in the renderer until `take_all_flats` or
`forget_all`. The draft only says "called between frames"; it also
never says what `set_levels_kept(2)` does to nothing held. **Fix**:
going to 1 retires the kept level's flats with the current tag (counted
in the next `release_due_flat`), or panics if one is held; a test for
each.

### Must fix before approval

**3. Section 2(a), the rule: levels four or more times apart flip every
frame.** When current and kept are 4× apart their bands touch with no
overlap: 8 serves (2, 8], 2 serves (0.5, 2]. Norms 6, 1.9, 2.1, 1.9,
2.1, ... give 8; 2 (kept 8); 8 (current 2 fails at 2.1, kept 8
fits); 2; 8; ... a level change every frame for as long as the norm
hovers at 2. Today's rule gives 8, 2, 4, 4, 4 (`layer.rs`
383-386): settled after one cold crossing. The draft's own example
(from 8, norm 1.9) makes this pair. Every flip is a reversal (cheap,
since rasters miss anyway under a changing L) and each frame is within
design/017's bound, but the frame's flattening alternates between two
levels each frame, and the brief asked for this case. **Fix**: say so
and accept it with a test, or add hysteresis to the kept choice (for
example, take ℓ' only if current fails by more than a factor of two, or
only for levels 2× apart), with the sequence above as a test case.

**4. Section 2(a) "What is held": the worst case is three levels in the
arena, not two, and capacity never shrinks.** `commit_flat` uploads the
new level (`layer.rs` 482-492) before `finish` retires the kept one
(540, 343-354), and released words are holes until the next flush
compacts (`metal/flat.rs` 374-377; `renderer.rs` 1661-1662). During a
cold crossing with two levels held, `end` reaches current + kept + new
+ old holes; growth doubles capacity (`metal/flat.rs` 313-319) and
compaction keeps it (591-597). The bookkeeping figure uses B's 20,592
flats (6 MB); when B is current the kept level is A's 50,620, about
15 MB at the draft's 0.3 KB a flat. **Fix**: state the peak as three
levels' words rounded up to a power of two, and the kept level's
bookkeeping at the larger level.

**5. Section 2(a) "The demo" and section 5: the existing `crossing`
block changes at h1.** "the `bench-second` blocks set 2" includes
`crossing`, whose frames alternate A and B (`bench_blocks.rs` 483-494):
with 2, every timed frame after the first two is a reversal, and its
check items change (`flats_released_A2` 20,592 to 0; `flats_held_A2`
and `flat_bytes_held_A2` count both levels; g7 values in
`data/g7-bench-second/b/runs.tsv`). This contradicts "The `crossing`
block stays as it is", breaks the q-series split figures used as h0's
baseline, and amends design/017's definition of the block ("so that
every frame changes the retention layer's level", `bench_second.rs`
12-14) without naming it in "What approval covers". **Fix**: keep
`crossing` at levels kept 1 and say so, or name the amendment.

**6. Section 5 "Rows": set-up frames inside the frame closure leak into
the harness's measures.** `Host::observe` takes wall span and thread
CPU around the whole `frames.frame()` (`host.rs` 247-268), and
`plain_measures` sums every command buffer since the last
`take_render_times` (`stages.rs` 307-315), so `gpu_cb_plain` and
`out.gpu` include the set-up frames unless their times are taken
first. The harness already has `Frames::setup`, "Work before each
frame, outside its wall span" (`host.rs` 55-60), called before each
warm-up and timed frame (`host.rs` 495, 512). **Fix**: name a `Frames`
implementation whose `setup` draws the set-up frames and takes their
render times; then `frame` is `bench_time`'s body unchanged.

**7. Section 5 "Items": `_T` items cannot come from the timed frame
through today's harness.** Items are passed to `h.block` before any
timed frame runs (`bench_second.rs` 56-64; `host.rs` 438-446, "the
block's items so far"). h0's and h1's Must pass rest on
`paths_uploaded_T`. **Fix**: record `_T` from an untimed rehearsal of
set-up plus timed frame in `second_check`, or name the harness change.

**8. Steps, h0 Must pass "on `cpu`": the block code is Metal-only.**
`second_check` requires a Metal stage (`bench_second.rs` 83-87) and
`bench_time` uses `metal_of` (`bench_blocks.rs` 497). A `cpu` test of
the set-up sequence needs it factored into a renderer-generic function
over `Stage`; name it.

**9. Expected gains, h1 cold blocks (−4 to −6.6 out): the q4 run
already contradicts this share.** q4 put both the flat map and
`flat_segments` in hash maps; the dearer crossing frame moved 84,999
to 84,211 µs, the cheaper 56,641 to 55,144 (`second-loop-speedups.md`
87-88). The 6.6 ms "inserts" share is the same kind of tree share as
q4's absent 4.6 ms search. Also at h1 the cold blocks switch from
levels kept 1 to 2, which removes the timed frame's retirement of the
other level and moves the compaction pf3 put in the crossing frame
(`second-loop-profile-2.md` 58-60): the delta is not the vector's.
**Fix**: cite q4's crossing figures, lower the expectation, and time
(d) apart from the levels change (or hold the cold blocks at 1 for the
comparison).

**10. Expected gains, h3: the falsifier cannot fail for the right
reason, and the range is chosen high.** `frame_cpu` is the measuring
thread's CPU (`bench_blocks.rs` 491, 509, 518). Moving flattening to
other threads lowers it whether or not wall time falls (threads on
efficiency cores, start-up, join waits are not CPU), and at 2 threads
an even split lowers it by exactly half of 23.7 ms, so "not falling by
half" fails on any imbalance. s = 1.86 to 2.55 is Line's; fp1 measured
Paragraph 1.67 to 1.98 and Glyph 1.35 to 1.65 (`flattener-profile.md`
225-232), and fp1's workers set user-interactive QoS (127-129), which
the draft lists as unknown. **Fix**: judge on `frame_wall`; give the
range from all three scenes (−6 to −14 ms).

**11. Section 2(b) and Q2 do not state the amendment fully.**
design/012 "Threads for flattening" fixes "the layer runs them on
threads the embedder lends, with the per-frame deadline passed through
(D-40)" (`design/012` 599-604); the draft has the demo run them, the
layer gaining none, and leaves the deadline as "Not known". D-40 says
the deadline is "designed where lent threads first appear"
(`decisions.md` 586-588) and expects lent threads not on efficiency
cores (580-583). OQ-31: "not every core, but one or two extra threads
... it would have to fit the timeline of OQ-32" (`open-questions.md`
333-336); h3 tests "all threads". **Fix**: Q2 states the departure
from design/012's shape, a cap of one or two lent threads, the QoS, and
either the deadline's path or an explicit deferral the owner approves;
h3's tests use 1, 2, 3.

**12. Steps: h3 cannot be built before Q2 is answered.** D-57 picked
"no flattening threads" (`decisions.md` 822); D-83 item 3 lets a draft
be built before approval but leaves D-1 otherwise unchanged
(1240-1244). "h3 exists only if Q2 is (a)" should say h3 waits for the
owner's answer, outside this side-branch build.

### Notes

**13.** Section 2(d) calls the vector "a D-83 item 1 change"; item 1
covers optimizations "the profile of the Paris zoom frame points at"
(`decisions.md` 1232-1236), and this share is the crossing frame's.

**14.** Section 3: `request_flat_checked` should check the witness's
`path().level` equals the frame's level. Today `make` is given the
level (`layer.rs` 92); a result computed ahead on a thread at another
level would be held under the wrong key (pixels, not safety).

**15.** Section 2(b): the per-instance closure updates `culled`,
`refused` and the box map (`frame.rs` 978-1090); the first loop must
not run it twice. A result consumed by move leaves nothing for a later
instance of the same path whose first `make` failed (today it is
flattened again, design/017 "Not known"). Say how results are keyed
and kept.

**16.** Section 1 / Context: `crossing_split.py` reads `samples.tsv`
(line 12), which `data/g7-bench-second/{a,b}` do not hold (only
`runs.tsv`, `summary.tsv`); cite the run directories that do.

**17.** "CPU and GPU add": q5 item 2 under the first preparation saved
1.1 ms of `frame_cpu` and `gpu_cb_plain` rose 1.1 ms
(`second-loop-speedups.md` 94-101); a CPU saving need not reach
`frame_wall` one for one. Worth a line under the expected gains.

**18.** `take_all_flats` documents "the held flats (in the flat map's
order) then the retired ones" (`layer.rs` 587-600); with two maps,
state the order (current, kept, retirees).

**19.** "nine words a fill": nine fields, eleven 32-bit words (`lx`,
`ly` are `u64`, `core/flat.rs` 634-637). Trivial.

## Checked and found right

- Levels kept 1: the stated rule reduces to `begin_frame` (`layer.rs`
  383-386) when no kept level exists; per-level maps with one level
  give today's ids, release order (`mem::take(..).into_values()`, 347)
  and counts.
- The draft's level sequence with 2 on `demo_second.rs`'s norms (√2 ×
  scales 1, 3, 10, 3, 2, 0.5): 2, 8, 16, 16, 8, 1 against `LEVELS`
  2, 8, 16, 16, 4, 1 (`demo_second.rs` 83-86). Right.
- No sequence draws outside design/017's band: every choice passes
  (ℓ/4, ℓ] or is `pow2_at_least`. A kept level is retired at the next
  new level, so at most two are held between frames.
- Release safety: the demo never calls `issued` (`frame.rs` 702-705),
  so retirees are released at once, as today; `metal` keeps queued
  paths (`flat.rs` 356-358, 384) and compaction writes a new buffer
  (591-597). Nothing new for a kept level.
- Witness soundness as specified: private fields, no `Default`/`From`,
  `Clone` of a valid value is valid, `fits` binds the key to the
  record; the key's fields are exactly those `validate_placed`,
  `piece_bound`, `item_bound` read (`core/flat.rs` 877-953). A stale
  or released id fails `book.get` (`metal/flat.rs` 346-351). Trait
  defaults revalidate, so `cpu`, `simd` and the stubs are unchanged.
- Kernel bounds with one pass (`flat.metal` 86-183): row search and
  subpath search capped at `FLAT_SEARCH_STEPS`, indices clamped to
  `p.rows`, `row.segments`, `row.subpaths`, `p.arena_words`, `p.slots`;
  `flat_expand` n = min(total, `p.items`). All CPU-written from the
  record's figures, the layout or a fitting witness, as the draft says.
- `Make` is matched only in `layer.rs` (constructed in `flat_layer.rs`,
  `frame.rs`; `gpuflat.rs`'s `Make` is another type). `SecondKind` is
  matched only in `bench.rs` 206-207 and `bench_second.rs` 51-52;
  `tests/bench_second.rs` matches none.
- Arithmetic: Section 1 rows sum to 68.5 (68.6 stated); 68.5 − 44.2 =
  24.3; back-out 24.3 + 16.2 = 40.5; back-in 40.5 − 21 + 14.9 ≈ 34;
  h3 23.7·(1 − 1/s) = 11.0 to 14.4; cold sum 85.5 − 6 − 4 − 12 = 63.5;
  ratios 85.5/66.7 = 1.28, 6.0/2.69 = 2.23; held bytes 10.63 + 6.01,
  11.99 + 4.73, 0.56 + 1.02, 0.77 + 1.33 MB match g7 `runs.tsv`
  (`flat_bytes_held_A`, `_B`); B culls 30,028 of 50,620; Tiger
  `segments_placed` 69,751 and 127,930; Paris 2048² 70,384 and 113,018
  (`gpu-transform-g7.md` 103); q5b split 56,111 and 85,495.
- [R] citations checked and right: `layer.rs` 79-99, 85, 93, 193, 318-
  365, 358, 378-391, 429, 474-482, 558-588; `renderer.rs` 846 (comment
  at 845-846), 3386-3397, 3387, 3417, 3461-3465; `metal/flat.rs`
  365-374, 383-408, 507-532, 591-600; `core/flat.rs` 238, 610-641,
  676, 846-856, 877-955; `flat_renderer.rs` 17-19; `frame.rs`
  1041-1050, 1056-1061, 1066; `bench_blocks.rs` 490-505;
  `bench_second.rs` 17-22, 205-214; `tests/bench_second.rs` 27-50;
  `flat_layer.rs` 476. Not right as paraphrased: design/012 "Threads
  for flattening" (finding 11).
- OQ-43 is the next free number (highest in `open-questions.md` is
  OQ-42).

## Not checked

- Whether `compare` accepts blocks present in B and absent in A (h0's
  timing against the commit before).
- Whether `DemoScene` and the resolved instances are `Sync` for scoped
  threads; whether scoped threads inherit QoS.
- The window's render thread code and how it would call
  `set_levels_kept`.
- design/007, design/014 and design/015 beyond the draft's quotations;
  `second-loop-profile.md`, `g3-stage.md`'s audit text,
  `gpu-transform-g7.md` beyond its crossing table.
- Whether the bench's `zoom`, `rotate`, `fracpan` and `deep-zoom`
  scripted views ever change level with levels kept 2.
- Any timing, test or build.
