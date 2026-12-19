# Review of design/017 (Draft): flattened paths kept and transformed on the GPU

Reviewer pass under D-83 item 3, brief `spinext/steps/r017.md`. Read
only; citations checked at `b54db26` (the demo's `frame.rs` and
`clip.rs` read from `git show b54db26:...`, since o3 changed them at
HEAD). Severity: **blocks the build**, **must fix before approval**,
**note**. No finding blocks the build: each gap below has a local fix,
and none, as I read it, gives wrong pixels or an unbounded GPU loop if
the builder does the obvious thing. Several would, if the builder
guesses wrong, which is why they must be settled in the text.

## Findings

### Bounds

1. **Must fix. "Sizes", "Per-frame work": a fill with n = 0 is not
   defined.** An empty path, or one made only of single-vertex
   subpaths (`flat.rs` 63-75 counts them as 0 segments), has an empty
   stored box once those are dropped. The corner box, its rows, P and
   I are then computed from nothing (a `walk_box`-style MAX/MIN
   sentinel under a non-zero A gives huge corners and a spurious
   `PlacedOutOfRange`). On the GPU, the clamp "l to the fill's n less
   one" underflows for n = 0, and "binary search over the table's
   segment bases" does not say which fill wins a tie: it must be the
   last fill whose base is at most g, as `batch_row_words` does
   (`rasterize.metal` 892-901), or a zero-segment fill is picked. Fix:
   a flat fill with n = 0 takes `FillBox::default()` and is never put
   in the transform table (or the table skips it); say "last base ≤ g";
   clamp with `max(n, 1) − 1` as `xform_int` does with
   `max(fills, 1u) - 1u` (`xform.metal` 36).
2. **Must fix. "Per flat chain": the scan's cap is the wrong
   quantity.** The draft scans the chain's per-segment item counts
   with "its cap the chain's I". The array scanned has the chain's
   segment count of words; the cap that keeps the read inside it is
   that count, not I (I ≥ ⌈9n/8⌉ > n). With the length word
   CPU-written it is harmless on valid data, but the clamp does not
   do what D-21's practice (`rasterize.metal` 65-81) asks. The
   `bound` argument of `scan()` (`batch.rs` 429-469), which sizes the
   dispatch, must also be the segment count. And `scan()` binds
   `values` from offset 0 (`Arg::Buf(values)`, 444 and 457); scanning
   one chain's slice of a flush-wide counts buffer needs an offset
   variant. Say so.

### Byte equality

3. **Must fix. "The API": `place` changes behaviour.** The draft
   moves `place` into `place_figures`, whose "empty-path test reads
   n = 0 instead of `points.is_empty()`". A path of one `MoveTo` has
   points and n = 0. Today `place` runs G2 to G7 on it (`flat.rs`
   465 tests `points.is_empty()`) and can refuse; with the n = 0 test
   it returns an all-zero `Placed`. SPEC R19b checks only the *empty*
   path by G1 alone, and the testkit's independent `place_ref`
   (`flat_reference.rs` 629: `flat.figures.is_none()`) agrees with
   today's code. So "`place` is unchanged in behaviour" is false, and
   g1's conformance against `place_ref` may fail. Fix: `FlatFigures`
   keeps the stored point count before the drop, or an `empty` flag,
   and the test reads that.
4. **Must fix. "What lives on the GPU": `upload_flat` validates
   nothing.** `FlatPath`'s fields are all `pub` (`flat.rs` 29-48), so
   a caller can hand over non-monotone `subpath_ends`, an end past
   `points.len()`, a last end that is not `points.len()`, points
   beyond `q_max`, or n over 2^20. Then `cpu` and `simd` panic in
   `transform_flat` (`&flat.points[start..end]`, 586), and G6 in
   `validate_placed`, which reads the figures' Q, no longer bounds
   the GPU's `long` products: overflow is undefined in MSL. That
   breaks "the same error on every renderer" and R46. Fix: upload
   checks those five properties (and |q| ≤ 2^29, flatten's own bound,
   `flat.rs` 379), recomputes n, the stored box, L_x and L_y and Q
   from the points, and returns a named error on all three
   renderers. Add the by-hand cases.

### Dispatches and command buffers

5. **Must fix. Summary, "Count": the dispatch figure assumes the
   chain count does not change, and the draft does not meet the
   brief's rule.** "1 + 4·c_f more dispatches than the same frame's
   chains today" holds only if c_f equals today's chain count c.
   Since P ≥ 3n, it will not on Paris: 3 × 1,277,120 + ⌈1,277,120 /
   16⌉ = 3,911,180 > 2^21 = 2,097,152. So two flat chains are certain
   from the n terms alone, not a "may", and three are likely once the
   length term (above 283,124 to pass 2^22) is added. That costs
   about 1 + 4·c_f + 20·(c_f − c) dispatches and c_f − c more sorts.
   Also, every fill with n ≥ 1 adds at least 4 to Σ P, so the chain
   count, and with it the dispatch count, grows with the number of
   fills, about three times as fast as today's exact walk. The brief
   says the count "must not grow with the number of fills or paths".
   "Not known" admits that today's count already grows; the
   Conclusion and Summary should say plainly that this design does
   not meet the rule either, and put the choice to the owner. Fix:
   correct the formula, state the Paris minimum, and add a question
   (for example, a tighter P from per-path pieces counted at upload
   under a reference scale, Q4 (c)).
6. **Note. `flush_queue`'s early return** reads only `self.queue`
   (`renderer.rs` 1603). The second queue of flat fills must be added
   there and to the swap and clear at 1657-1660.

### Lifetime

7. **Must fix. "What lives on the GPU": where the CPU-written
   per-fill rows and `BatchFill`s go.** They are written every flush
   and read by the GPU. Unless they go into the staging set, under
   its busy-until (`flush_queue` 1618-1633, design/014), the CPU can
   overwrite a table the previous frame's command buffer is still
   reading, and pixels are wrong. Name the buffer: a new table in
   `Tables`, laid out by `plan_flush`.
8. **Must fix. "Upload": growth copies "the live paths" only.**
   Compaction copies "every path that is live or named by a queued
   fill"; growth must do the same, or copy the old buffer verbatim.
   Otherwise a fill queued on a released path reads moved or missing
   words. Say also whether growth rewrites bases.
9. **Must fix. "GPU, per flush": chain offsets.** The chains'
   segments, fill indices and item counts "lie one after another" in
   one flush-wide buffer and are bound at each chain's offset. Today
   every chain table is bound at an offset aligned to `TABLE_ALIGN` =
   256 bytes, chosen because it is accepted on every Mac GPU
   (`batch.rs` 61-65). Chain c's segment offset 16·s_c is not
   aligned. Pad each chain's start (and say how `flat_transform` maps
   g past the gaps), or show that the unaligned offset is valid.

### The layer

10. **Must fix. "The API", `spinext-retain`: commit's error contract
    and the request API.** `Layer::commit` promises that on `Err`
    nothing is rasterized or kept and the layer is as it was before
    the frame (`layer.rs` 215-222). The draft's commit makes three
    renderer calls (`upload_flat` per new path, `rasterize_all`,
    `rasterize_placed_all`) and says "both validated before either
    retains anything". No `FlatRenderer` method validates without
    retaining. It can be met: the layer runs `validate_prepared_fill`
    and `validate_placed` (both in core) before any call. The draft
    must say that, and say what happens to paths already uploaded
    when a later call fails (released, or kept as current-level
    paths). Two more gaps: (a) `Make::Placed(flat, placed)` names a
    `FlatId` at request time, but the draft uploads at commit, so the
    miss must name a pending path; (b) nothing says how the layer
    knows the level before the frame's first `request_flat`
    (`make` must flatten at some level). A frame-start call taking
    ‖M‖_F, or the level passed by the caller, is needed. Coarsening
    "when every request of a frame is at most a quarter" can only be
    decided at commit, so it takes effect the next frame; say so.
11. **Note. Level history is part of the frame's input.** Under
    hysteresis the segments of a frame depend on earlier frames. R46
    holds, since the scene's fills include their level, but the
    `cpu` reference in g7 must replay the same level sequence.
    Check whether the `bench` zoom views (A and B alternate) straddle
    a power of two of ‖L‖_F: if they do, rule (b) re-flattens every
    frame and rule (a) never does, which should be stated against
    g7's expected numbers.
12. **Note. `FlatId` exhaustion**: `new_id` panics when raster ids
    run out (`renderer.rs` 1515). At 50,620 uploads per Paris
    level crossing, a u32 lasts about 84,000 crossings. An error is
    better than a panic; say which.

### Culling on the corner box

13. **Must fix. "Culling and clipping": where the f64 box comes from,
    and when.** Culling uses "the corners of the stored path's f64
    box under L", that is F3's box, which is in `FlatFigures`. But
    "Flattening is lazy: a culled or clipped fill is never
    flattened", so a fill to be culled has no figures yet. F3's box
    is the control-point box (SPEC F3: every point of every command)
    and does not depend on the level. Fix: compute it once per path,
    held beside the scene or in the layer. Also state the condition
    that makes "contains today's box" exact in floating point:
    `transformed_box` computes x' = (l00·x + l01·y) (`clip.rs`
    99-130 via R18's `transform`, 139); each rounding step is monotone in
    x and in y, so the same expression on the four corners bounds
    every point. With a different expression or order it may not.
    Last, corner-box culling must be under `Second` only: under
    `First` it keeps more fills and breaks `frame_oracle.rs`'s
    field-by-field lockstep (`frame_oracle.rs` 1-12), which g7 says
    stays unchanged.
14. **Note. `validate_placed`'s limit**: 2^20 − 1 per corner vertex,
    against `validate_prepared_fill`'s 2^20 (`MAX_PREPARED_COORDINATE`,
    `limits.rs` 21; `prepared.rs` 71). It is stricter, and it applies
    to box corners that need not be vertices. The claim that `place`'s
    output always passes is [I]. If it is wrong for some fill, that
    fill becomes a commit error instead of an R19 fallback. Have the
    layer run `validate_placed` at request time and fall back on
    failure: it is O(1) and in core.

### Steps

15. **Note. Steps g3 and g4: `Stages` other than `All`.** `metal`'s
    `rasterize_all` sends fills to `add_on_cpu` when not every stage
    runs on the GPU (`renderer.rs` 2834-2838). `rasterize_placed`
    needs the same branch (CPU `transform_flat`, then `add_on_cpu`).
    No step names it.
16. **Note.** No step needs a protected file as far as I can see.
    New counts words grow `RC_WORDS` (`msl.rs` 72). The existing
    tests use it generically (`gpu_bounded_loops.rs` 214, 244;
    `tests/layout.rs` 260), so they still build, but the draft should
    give the new word indices. g7 changes the existing `bench_blocks`
    (by adding a variant); say whether existing block names and
    outputs stay as they are, for the A/A baselines.

### Claims about the code

17. **Note. D-21** is "GPU tests run only when asked for"
    (`plan/decisions.md` 234). The rule that every loop is bounded by
    data the CPU wrote is in `rasterize.metal` 65-81 and design/007.
    The brief makes the same slip.
18. **Note. "Removed per flat fill [R, ... `renderer.rs`
    1691-1750]"**: those lines are `write_tables`, the staging copies
    only. The validation walk is `rasterize_all` 2828-2830, and the
    copy and both walks are `queue_fill` 1473-1505.

### The expected gains

19. **Must fix. "Expected at g7": the Paris range does not follow
    from its own terms.** 72.93 − (13.7 + 16.9 + 3.5 + 3 + 4 = 41.1) +
    (2 to 8) + (1 to 3) gives 34.8 to 42.8 ms, not "35 to 40". For
    2048², the same items from pf1's 2048² table (11.63 + 2.61 + 2.35
    + 3.89 + 4.70 + 7.58 + 3.44 + 3.66 + about 4 = 43.9) give 84.07 −
    43.9 + 3 to 11 = 43.2 to 51.2, not "45 to 50". Tiger: "about 0.6
    ms" removed in "The experiment" against 0.33 + 0.4 = 0.73 ms
    (27% of 2.73) in "Expected". Also say that the GPU wait is about
    the whole GPU time (`gpu_cb_plain` 13.52 against the wait's 14.64
    ms; 22.95 against 23.97 at 2048², pf1 table and categories). The
    GPU is not hidden behind the CPU, so every added GPU millisecond
    (the stage, 16 to 18% more segments and pieces, one or two more
    sorts from finding 5) adds to the wall one for one. What could
    remove the gain: c_f − c extra chains (24 dispatches and a sort
    each); the pool's entry reservations at about 3× (P) before
    `learn`, which can grow the pool; and more place-item candidates
    from the looser box.

## Checked and found right

- **P**: per sloped segment pieces = crossed_y + crossed_x + 1
  (`renderer.rs` 2597-2598, `raster.rs` 690-693, 716). crossed ≤
  (|d| + 31)/32. |ΔX| ≤ (|A00||Δq_x| + |A01||Δq_y|)/2^39 + 1, since X
  is S/2^39 rounded to nearest and C cancels. Summing gives ≤
  num/2^44 + n/16 + 2.9375n, which is ≤ the draft's P. No input
  exceeds it as long as the GPU's vertices are `transform_point`'s.
- **I**: ⌈(M + 1)/8⌉ ≤ M/8 + 1 and M ≤ (|dx| + |dy| + 31)/32. The sum
  is ≤ num/2^47 + n/128 + n·(1 + 31/256), and 1.1211 ≤ 9/8. I ≤ P
  term by term, so a chain's Σ I ≤ its Σ P ≤ 2^21, which fits the u32
  scan totals and `counts` (`batch.rs` 341).
- **Ranges**: G6 gives |A_i0|·L_x ≤ 2n·2^63 < 2^84, so P < 2^42.
  That fits u64, and u128 is enough for the numerator.
- **Vertex rule**: the kernel's `(A0·q_x + A1·q_y) + C`, `+ 2^38`,
  `>> 39` matches `transform_point` (`flat.rs` 561-573) and
  `xform_int` (`xform.metal` 25-46). G6 includes the tie term, so
  nothing wraps.
- **Segment assembly**: the successor and closing pair match
  `transform_flat` (581-614); dropping single-vertex subpaths keeps
  the same order; a zero-length segment has 0 items and 0 pieces.
- **Expand**: "the last j with pos[j] ≤ gid" never lands on a
  zero-count segment, because a zero-count j has pos[j+1] = pos[j]
  unless j is last, and then pos[j] = total > gid.
- **`open` false** for closed subpaths. The header's j0, rows, i0,
  i1 and open come from the entries (`batch_header`, `rasterize.metal`
  834-872), so a looser `BatchFill` box does not change header bytes.
  It changes only the row-word layout, which R46 allows.
- **Figures from the reports**: 10.2, 11.6, 0.56 and 0.77 MB (from
  p3-6's stored counts); 0.345 and 0.397; place at 39.1 ns a fill
  ((4,572 − 1,277,120 × 2.03 ns)/50,620); 2 to 7.6 ms for 50,620
  fills at 40 to 150 ns; 9.96 and 31.5 µs and 1.16 and 1.11 (x12b);
  the pf1 figures 72.93, 58.08, 13.7, 16.9, 3.5, 4.62, 3.45 and
  14.64; about 40 MB and 31 MB of per-flush buffers.
- **Citations matching the code** (31): `flat.rs` 526-538, 561-573,
  581-610; `kernels.rs` 567-569; `renderer.rs` 713-745, 1475-1508,
  1807-1836, 1840-1845, 1982-1989, 2595-2606, 2599; `raster.rs` 70,
  690-693, 698; `batch.rs` 6-17, 334-349, 429-469; `rasterize.metal`
  65-81, 409, 719, 880-912; `xform.metal` 25-46; `layout.rs` 759,
  1050-1065; `clip.rs` 47, 99; `frame.rs` 163-168, 595, 608-613,
  615-618, 653-660 (at `b54db26`); `view.rs` 331-355; `fixtures.rs`
  282. The two that do not match are findings 17 and 18.

## Not checked

- Anything on a GPU: whether Metal accepts unaligned buffer offsets
  (finding 9), and whether retained command buffers keep a replaced
  arena alive (the pool's compaction relies on the same mechanism,
  `batch.rs` 21-22).
- The proof that a corner vertex of the stored box stays within 2^20
  − 1 under G3 and G7. I followed it only far enough to find it
  plausible (stored points are clamped to the rounded box edges,
  `flat.rs` 209-210).
- `GpuPool`'s growth and compaction policy under reservations about
  3× today's, and whether `place_items_from_bounds` sizes anything
  from the bounds.
- `model/`, `batch_hooks.rs`, `xform_hooks.rs`, the workloads
  (`flat_bench.rs`, `bench_blocks.rs`), `view.rs` beyond `place`, and
  design/008, 014, 015 and 007 in full (read by section only); SPEC
  R42 to R45; D-51 to D-58.
- The demo at HEAD (after o3): citations were checked at `b54db26`
  as the draft states. Line numbers in `frame.rs` and `clip.rs` have
  moved since.

## Second pass

Revision `5f7bffd` against `a7eba3c`, read in full. Same rules: read
only, citations at `b54db26` unless noted.

### Findings

No finding blocks the build.

1. **Must fix. "A tighter proven bound": define R as cyclic runs.**
   My derivation of P' (below, "Checked") holds only if R counts, for
   each subpath, its *cyclic* number of monotone runs. That is the
   number of sign changes of u·Δq around the subpath, closing segment
   to first segment included, with zero products skipped (neutral).
   It must be summed over subpaths at one u and maximized over u. The
   text says "its subpaths' sign changes of u·Δq" and leaves both
   points open. Counted along the sequence without the wrap, a
   subpath whose first and last non-zero signs differ has one more
   run than sign changes. Example: the square (0,0), (10,0), (10,10),
   (0,10) under u = (1, 0) gives signs +, 0, −, 0: one change counted
   linearly, two runs. That counting puts each subpath's "+33/32 per
   run" one short, which can undercount by up to 33/32 per subpath
   per axis. I did not construct a placement that then exceeds P'
   (the maximum over u often recovers it), so treat this as an
   unproven risk to the bound, not a demonstrated failure. If a zero
   product were counted as a sign of its own, R would only be larger,
   which is safe. Fix: write the definition exactly, and add mutations
   "R counted without the wrap" and "zero products as a sign".
2. **Must fix. "Every loop and index bounded by data the CPU wrote"
   (lines 293-297) is not true of the chain the flat fills feed.**
   `batch_emit` writes `keys[at + n]` (`rasterize.metal` 385, 393)
   with `at` a scan position. The kernels' own rule says such indices
   "are not clamped: a wrong count upstream can make them access past
   a buffer" (65-81). `batch_heads` and `batch_compact` run to
   `rc[RC_KEYS]` without a cap (500, 513, 744). The keys buffer is
   sized from the chain's Σ P (`keys.reserve(device, input.pieces_bound)`, `batch.rs` 481).
   Today that bound is the exact walk's, so it cannot be exceeded.
   Under this design it is a derived bound (P [I], P' [I], R computed
   by a new sweep), and any error in it writes past the keys buffer
   on the GPU, not merely drops pieces. Fix: either clamp (emit skips
   a write at or past `pieces_cap`, and the three key-count readers
   take min(rc[RC_KEYS], pieces_cap)); this changes existing kernels
   whose bytes stay the same on valid data, and the change needs
   `gpu_bounded_loops.rs` cases. Or state that the bound's proof and
   its tests are what stand between a mistake and an out-of-bounds
   write, and add a by-hand case at the bound's equality.
3. **Must fix. Step g0 must build R before its tests exist.** g0
   item 2 counts Σ P' "with each path's R and the time to compute
   it", and Q4's pick rides on that count. So the exact angular sweep,
   the hardest new algorithm in the design, is written in a timing
   unit before g1-t's tests (D-19), with nothing to check it. A wrong
   R picks (b) on wrong figures, and (b)'s P' then sizes the keys
   buffer (finding 2). Fix: g0 also computes R by brute force (runs
   at directions just either side of every Δq's normal, O(n²) a path,
   offline) and requires sweep = brute force on the corpus, Tiger and
   Paris before its count is used. Then g0 can decide Q4 as claimed.
4. **Must fix. "Levels" and "`spinext-retain`": the norm and a failed
   commit.** (a) Commit "decides" coarsening when "every request of a
   frame was at most a quarter", but `request_flat(path_key, make)`
   carries no norm. Only `begin_frame(norm)` does. Say that the
   caller passes the frame's largest norm and that coarsening reads
   it. (b) The unwinding (lines 551-556) releases this commit's
   rasters and flats. It does not undo `begin_frame`'s move to a finer
   level, or the scheduled retirement of the old level's paths. After
   a failed commit the layer then does not "hold what it held before
   the frame". Say that the level and the retirement happen only on a
   successful commit, or are restored.
5. **Note. `validate_flat` leaves e unchecked.** `place_figures` uses
   `pow2(exp + 5 + 39)`, which `debug_assert`s −1022 ≤ j ≤ 1023
   (`flat.rs` 92-95). A crafted `FlatPath` with an e out of F5's range
   panics in the layer in debug builds. Check e against F5's range in
   `validate_flat`. bbox, origin and h need no check: the corner box
   from the stored points is what `validate_placed` bounds.
6. **Note. "I ≤ P term by term" (line 333)** does not carry over to
   P'. Under Q4 (b), I can exceed P' by about 0.13 n. Nothing breaks:
   the scan scratch is sized from max(pieces, items) (`batch.rs`
   337-338), and Σ I stays far below 2^32. But the sentence should
   say it holds for P only.

### Status of the first pass's eleven must-fix findings

- 1 (n = 0, tie, clamps): settled, lines 197-200, 253-257 and 267-270.
- 2 (scan cap, bound, offset): settled, 271-279.
- 3 (`place`'s empty test): settled, 62-64 and 521-526.
- 4 (upload checks): settled, 128-138, except e (finding 5 here).
- 5 (dispatch count): settled, 26-31, 41 and 299-314; Q4 put to the
  owner.
- 7 (staging table): settled, 232-239.
- 8 (growth copies): settled, verbatim copy, 155-163.
- 9 (alignment): settled, 241-249 (64 segments, 32 items, all
  multiples of 256 bytes).
- 10 (layer contract and API): mostly settled, 455-459 and 534-556;
  the norm and the unwinding of the level are still open (finding 4
  here).
- 13 (culling box): settled, 393-429.
- 19 (expected gains): settled, 651-673. 72.93 − 41.1 + 3.0 to 10.6 =
  34.8 to 42.4, consistent with the Summary's 35 to 43.

### Checked and found right

- **P' holds, given finding 1's definition.** The derivation, from
  the code's count per sloped segment of crossed_y + crossed_x + 1
  (`renderer.rs` 2597-2598):
  - The sum of the +1 terms is at most n.
  - Fix a row of A, u = (A00, A01). Exact ΔS = u·Δq (C cancels), so a
    run of segments with u·Δq of one sign, zeros allowed, has exact S
    weakly monotone. The vertex rule's floor((S + 2^38)/2^39) is
    monotone in S, so the rounded X is weakly monotone over the run.
  - Within a monotone run, `crossed` counts multiples of 32 *strictly*
    inside each segment's span, and the spans meet only at vertices.
    So the run's Σ crossed_x is at most the multiples strictly inside
    (X_start, X_end): at most (|ΔX_run| + 31)/32.
  - |ΔX_run| ≤ |exact ΔS_run|/2^39 + 1. Summing over the runs, Σ
    |exact ΔS_run| = Σ_seg |u·Δq| ≤ |A00|·L_x + |A01|·L_y.
  - So Σ crossed_x ≤ (|A00|·L_x + |A01|·L_y)/2^44 + (33/32)·R_x, with
    R_x the runs at u. Likewise for Y with row 1, and R_x, R_y ≤ R.
    The total is P'.
  - Cases checked against this:
    - Rotation, shear and reflection: R maximizes over every u, sign
      included.
    - A closing subpath: the cyclic run may wrap through the closing
      segment, and disjointness still holds.
    - Zero-length and axis-parallel segments: u·Δq = 0, neutral in
      either run. Horizontal segments add 0 pieces and only loosen
      the bound.
    - A run that one row makes non-monotone is not a run at that u;
      R counts the runs per direction, not fixed runs.
  - No input exceeds P' under a correct R. P itself holds as in the
    first pass.
  - If either bound is exceeded, the items side stays clamped
    (`flat_expand` at I, `RC_ITEMS` at min(total, I)), but the keys
    side does not (finding 2).
- **Padding**: no padded slot produces an item or a piece, or is read.
  Padding falls only between chains. The scan reads the chain's
  segment count from its padded start, `flat_expand` searches only
  those positions and writes items below min(total, I), and
  `raster_count` and `batch_emit` read items below `RC_ITEMS`. Stale
  words in the gaps of the private buffers are never read. Offsets:
  64 × 16, 64 × 4 and 32 × 8 bytes are multiples of 256.
- **Empty fills and the tie rule**: an empty fill or one with n = 0
  has no transform row, so no run of rows of zero length exists; "the
  last base ≤ g" is right in any case. The `BatchFill` of an empty
  fill gives an empty header (`batch_header` 856-861).
- **Staging table**: it is in the flush's staging set under
  busy-until. A frame encoded while the previous one is in flight
  takes the other set, or waits once (counted) as today
  (`take_staging_set`). The GPU-private buffers are ordered by hazard
  tracking, as the chain scratch is. A grown buffer leaves the old one
  retained.
- **`FlatRef::Pending(i)` and the commit**: the layer validates
  pending uploads and placed misses at request time and prepared
  misses before any call, so only non-validation errors remain.
  Releasing a raster that is still queued drops it from the queue
  (`release`, `renderer.rs` 2843-2851); releasing a fresh flat leaves
  only a hole.
- **Control box in floating point**: `clip.rs` 139 computes
  (l00·x) + (l01·y) with separate roundings (Rust does not contract
  to FMA). Round-to-nearest multiplication by a fixed factor and
  round-to-nearest addition are each monotone, so the corner computed
  by the same expression bounds every control point. The text
  requires the same function and order (lines 409-413).
- **No narration**: no mention of a review, a revision or an earlier
  draft in the document (searched: review, revis, draft, finding,
  corrected and others).
- **Protected files**: no step needs one. g7 adds bench blocks under
  new names. Finding 2's clamp would change existing kernels and
  `gpu_bounded_loops.rs`, neither of which is on the protected list.
- **New citations checked**: `flat.rs` 379, 465; `xform.metal` 36;
  `rasterize.metal` 892-901; `batch.rs` 61-65, 444, 457;
  `renderer.rs` 1515, 1603, 1618-1633, 1657-1660, 2828-2830,
  2834-2838, 3274 (`force_piece_capacity`, in `testing`, which
  `spinext-timing` already uses); `clip.rs` 139; `flat_bench.rs` 417
  (`level_for`). All say what the text says.

### Not checked (second pass)

- Whether the maximum over u of a *linear* sign-change count can
  actually fall below the cyclic runs a placement realizes. I did not
  search for a counterexample to finding 1; I only showed the gap.
- The angular sweep's own correctness and its O(n log n) claim, and
  whether `sort_indirect` clamps its key count to its capacity.
- Anything on a GPU; `model/`; the layer's code beyond `commit` and
  `request`; whether `DemoScene` paths are in the anchored coordinates
  `transformed_box` receives.

## Third pass

Revision `e5df28c` against `5f7bffd` (`design/017` only). I checked
only what changed. Read only; code at HEAD.

### Findings

No finding blocks the build.

1. **Must fix. "Reporting": a flush whose bound was exceeded can go
   unreported indefinitely.** The overflow words are read at
   `take_staging_set` and in `sync_pool`. `take_staging_set` runs only
   for a flush with chains (`flush_queue`: "A flush without chains
   ... neither waits nor writes"). `sync_pool` runs only on waiting
   paths (`add_on_cpu`, CPU place; `renderer.rs` 1538, 2286). After
   the last zooming frame, a run of move or pan frames makes no
   chains. The layer then keeps reusing the wrong rasters, and nothing
   reads the word until the next frame that rasterizes, or never if
   the renderer is dropped first. "One or two flushes late" holds only
   while flushes keep making chains. Fix: read a staging set's
   overflow words as soon as its busy-until is seen complete. That
   can be in `learn_complete`, which every flush already runs without
   waiting as completed advances, or in `poll_flushes`. Also check
   them on drop after the renderer's final wait, if it has one. The
   renderer must also remember, per set, which chains' `rc` tables
   the last flush wrote (offsets and count), since the next flush's
   `write_tables` overwrites them. Say so. Also have the tests that
   assert `bound_overflows` = 0 sync at the end of the sequence.
2. **Note. Q5's option (a) is stale** (lines 870-871: "coarser a
   frame after every request fell to a quarter"). The levels section
   now coarsens in the same frame, at `begin_frame`, when max_norm is
   at most a quarter of the current level. Make the question match
   it.
3. **Note. "A request whose norm exceeds max_norm is refused by G2"**
   (line 538) is true only when that norm also exceeds the frame's
   level, which is the power of two at or above max_norm. Say
   "exceeds the frame's level".

### Checked and found right

- **The clamps keep every access in the reserve, for a bound too
  small by any amount.** I followed the chain from `encode_emit`
  through `encode_sort_reduce` (`batch.rs` 481-699).
  - `walk`'s cap stops `batch_emit`'s writes at `p.pieces_cap` =
    max(Σ P, 1). The keys are reserved for Σ P
    (`keys.reserve(device, input.pieces_bound)`, `batch.rs` 481).
  - Thread 0's min on `RC_KEYS` is not read in its own dispatch.
  - Every later reader then sees at most Σ P:
    - the sort (`IndirectCount.max_count` = bound, `batch.rs`
      572-577);
    - `batch_heads` (min added);
    - the flags scan (cap = bound);
    - `raster_run_starts` (gated on `RC_KEYS`, writing below
      `RC_RUNS` ≤ keys);
    - `raster_run_sums` (`min(rc[RC_KEYS], keys_cap)`, 533);
    - the second scan (cap = bound);
    - `batch_compact` (gated on `RC_RUNS`; entries ≤ runs);
    - `batch_prefix` (min with `pieces_cap`, 804);
    - `batch_header` (lower_bound over `RC_ENTRIES` ≤ `pieces_cap`
      entries, within the 4·P-word `entry_fill` and `entry_row`);
    - `batch_advance` (entries ≤ Σ P, which the pool reserved for
      the chain).
  - On the items side, `raster_count` and the item scan stay within
    I through `RC_ITEMS` = min(total, I), and `counts` is sized I.
  - I found no kernel the revision missed. A thread-0 gate is no
    issue: when `RC_ITEMS` is 0, the key total is 0 anyway.
  - Each change only adds a condition. `raster_emit` and
    `raster_count` pass `UINT_MAX`, no existing cap is loosened, and
    when no bound is exceeded every byte is today's.
- **Timeline of the report.** Reading a staging set's `rc` words
  after its busy-until is complete is a CPU read the timeline allows,
  with no new wait. Any wait at `take_staging_set` is today's, and is
  counted.
- **R.** The cyclic count with zeros dropped gives 2 for the square
  under every u. A repeated point gives Δ = 0, which is dropped. The
  subpath is always closed by Δ_{k−1} = p_0 − p_{k−1}, as
  `transform_flat` closes it. A cycle with any non-zero product has
  both signs, since ΣΔ = 0, so its runs equal its sign changes. At a u
  exactly on a normal (axis-aligned rows), dropping zeros cannot raise
  the count, so R(u) ≤ R.
  - P' as restated follows. Per run, (|ΔX_run| + 31)/32 ≤ exact/2^44
    + 1, within the 33/32 used, and the two rows give (33/16)·R.
  - The brute force (both sides of every normal, a zero u·Δ_j broken
    by ±Δ_i·Δ_j) visits every interval of directions. Δ_j ∥ Δ_i with
    Δ_i·Δ_j = 0 needs Δ_j = 0, which is already dropped. It is a
    sound check for the sweep.
- **`begin_frame(max_norm)`.** "p ≤ current/4" and "max_norm ≤
  current/4" agree, since current/4 is a power of two. The pending
  level becomes current, and the old level's paths retire, only at a
  successful commit; a failed or abandoned frame discards both.
- **e's range.** −988 ≤ e ≤ 931 is flatten's own range: h from 2^−960
  to just below 2^960 gives biased exponents 63 to 1982, and e =
  biased − 1051. Then 2^(e+44) spans 2^−944 to 2^975 and 2^(−e) spans
  2^−931 to 2^988, all normal, inside `pow2`'s assertion (`flat.rs`
  92-95).
- **Counts words.** `RC_FLAT_LEN` = 8, `RC_FLAT_TOTAL` = 9,
  `RC_OVERFLOW` = 10 and `RC_WORDS` = 11 come after `RC_BASE` = 7 and
  collide with nothing. The CPU's zeroing of the `rc` table clears the
  overflow word for each chain.
- No narration of drafting or review in the diff. No protected file
  is needed: the kernel changes and `gpu_bounded_loops.rs` cases are
  not on the protected list.

### Not checked (third pass)

- The sorter's own handling of an indirect count against
  `max_count`, inside `spinext-sort`.
- Whether a wrong corner box (as opposed to a wrong count) is
  guarded. The overflow words do not detect it. The box is exact by
  monotonicity, so I left it.
- Anything on a GPU.
