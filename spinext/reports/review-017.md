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

## Fourth pass

Revisions `b0b8209` (g0's results) and `b71332c` (the API the test
agent found undefined), and the uncommitted skeleton in
`.claude/worktrees/spinext-017` (written at `b0b8209`). Read only;
code at HEAD of `spinext`. Severity for this pass: **blocks the
build**, **must fix before** the step named, **should fix**, **note**.

### Findings

No finding blocks the build. Six must be fixed before the step named.

1. **Must fix before g2-t. "Reporting", "Test surfaces":
   `bound_overflows` is a per-flush field that no read reaches.**
   `FlushLog` is replaced whole at every flush (`flush()`,
   `batch_hooks.rs` 140-145; `flush_queue`, `renderer.rs` 1637-1640:
   `..FlushLog::default()`), but the overflow words are read only in
   `poll_flushes`, at a fold, or at drop, after the flush completed. So
   the count lands in, or is wiped by, whichever later flush's log is
   current. And `flush()` waits (`sync_pool` calls `wait_flushes`,
   `renderer.rs` 1971-1977) without calling `poll_flushes`, so
   "`bound_overflows` 0 after a `flush()`" passes even if the words
   are never read. The skeleton's `gpu_flat_renderer.rs` already
   asserts exactly that (`r.flush_log().bound_overflows`, line 542).
   Fix: make it a counter kept since the renderer was made, read
   through its own hook (not `FlushLog`). Have `flush()` (and
   `sync_pool`, which has just waited) read every completed set's
   words. Say that the words are counted and forgotten before the
   panic.
2. **Must fix before g2-t. "Test surfaces", the model: the layout is
   not pinned down, and the stage = model equality depends on it.**
   (a) "The row's output base is the fill's padded index" reads as an
   index rounded up. It should be the chain's `segment_base` plus the
   prefix of n over the chain's earlier fills: absolute, with no
   padding between fills. (b) The subpath ends are "one past its last
   point, relative to the base": in points from the path's first point,
   or in words from `arena_base`? (c) Point word order (q_x then q_y,
   as i32 bits). (d) The next chain's `segment_base` =
   round_up(previous base + segments, 64), and its `item_base` =
   round_up(previous item_base + item_bound, 32), from the bound, since
   the total is unknown to the CPU. Say both, and that chain 0 starts
   at 0. (e) The lengths of `segments`, `fill_index`, `item_count` and
   `items`, and of the `arena` read back (used words, not capacity).
   A test agent pinning `flat_tables`' words and a builder reading the
   GPU buffers will otherwise choose differently.
3. **Must fix before g2. Step table: g2 cannot "add files only".**
   `model/flat.rs` needs `pub mod flat` in `model.rs`. Its
   `FlatStageOutput.rc: Vec<[u32; RC_WORDS]>` and its
   `RC_FLAT_LEN`/`RC_FLAT_TOTAL`/`RC_OVERFLOW` words also need the new
   constants and `RC_WORDS` = 11 (`msl.rs` 72, today 8), which the text
   puts in g3 ("Changes to existing kernels, in g3"). Move the
   constants to g2, or say g2 edits `msl.rs` and `model.rs`. State
   `RC_WORDS` once: lines 256 ("becomes 10") and 292 ("becomes 11")
   invite a test pinning 10.
4. **Must fix before g2-t. `force_flat_reserve` and the guards.** As
   defined, the hook cannot make a kernel go out of bounds. Buffers,
   caps and the sort's `max_count` share the reserve. Every key reader
   takes min with `pieces_cap`, and `RC_ITEMS` = min(total, reserve).
   The pool's per-fill entry reservation from P is at least the reserve.
   A forced-but-unexceeded reserve correctly reports nothing. But the
   test cannot see a broken `flat_expand` clamp. The guard words sit
   after "the keys, the chain scratch and the pool's reserved range"
   only. Under a forced item reserve, chain c's overflow lands in chain
   c + 1's item region of the shared buffer, not past it. And the
   mutation list has no "`flat_expand` clamp removed". Fix: guard words
   after each chain's item region (or one-chain cases with a guard
   after the items buffer), and that mutation. Also say that
   `run_flat_stage` and `run_flat_chains` run `validate_flat` and
   `validate_placed` and panic on failure, so no test feeds the kernels
   a `Placed` past G6 (overflow of `long` is undefined in MSL).
5. **Must fix before g2-t (layer tests). "`spinext-retain`": the
   frame state and the API around it.** (a) Does plain `commit` after
   `begin_frame` make the pending level current? `level()` is "None
   until a `commit_flat`", but the skeleton's `layer_levels.rs` promotes
   the level through `commit` (lines 139, 212-220). Decide. (b) What do
   `Committed.prepared` and `.segments` count for placed misses? (c)
   `take_all`, `forget_all`, `len` and `bytes_held` (`layer.rs` 239-270)
   say nothing about flats. At teardown the held and retired `FlatId`s
   are lost. Add the flats to them, or add `take_all_flats`. (d) The
   unwinding list against the real fields (`layer.rs` 64-82): `index`
   and `miss_values` are dropped with "wants, misses" (fine). Name the
   new ones: the placed misses, the per-frame map from (path, level) to
   `Pending(i)`, and the pending level. Say what happens if a `release`
   or `release_flat` fails during the unwinding.
6. **Must fix before g1-t completes. P and I are tested only as upper
   bounds.** Every test of `piece_bound`, `item_bound` and
   `PlacedBounds` is an inequality against actual counts. So a P too
   large (4n for 3n, or ⌈n/8⌉ for ⌈n/16⌉) passes everything and
   silently costs chains (0.3 ms each). Fix: add by-hand exact values
   (SPEC 9.10's square and a sloped triangle under two `Placed`s:
   rows, columns, row0, column0, P and I) and the mutation "P with 4n".
7. **Must fix before g1-t completes. Exhaustion and "retains nothing"
   on `cpu` and `simd`.** `FlatStore::starting_at` exists, but no
   `CpuRenderer` or `SimdRenderer` constructor or hook reaches the
   store. So "exhaustion is per renderer" cannot be written for
   them through the trait. Add one, or say the store's test stands for
   both. `check_flat_errors`' "retaining nothing" has no observable
   through `dyn FlatRenderer`. Name one, for example the next
   `rasterize` returning the id the failed call would have taken, if
   that is the contract. `check_flat_uploads`' "ids in order" should
   say "consecutive from the first", since `check_flat_all` reuses the
   renderer.
8. **Should fix. Q4: "Decided: (a)" without a decision or the
   criterion.** D-84 leaves Q4 open until g0. PROGRESS (14:30) says
   Josh has not answered, and no D-85 records it. `b71332c` also
   dropped the criterion `b0b8209` stated: P' only if within one chain
   of today on Paris *and* its sweep under a tenth of `flatten`. The
   pick does follow from that criterion. P' is within one chain (2
   against 2), but the sweep costs 2.0 times `flatten` on Paris and
   2.8 to 3.0 on Tiger (`counts.tsv` `r_sweep_over_flatten` 2.0047,
   2.0481, 2.8467, 3.0484), twenty times the threshold. Restore the
   criterion and write "Pick: (a)".
9. **Should fix. "Expected at g7": the per-term labels were lost in
   `b71332c`.** `b0b8209` labelled each term: u1's rows [M] after o1;
   o1's 5.2 ms "its 1280 × 800 share scaled by segments" [I]
   (4.63 × 1.447/1.277 = 5.25); the stage "unmeasured". The current
   text has none of these. "About 3.0" and "about 4.0" are pf1's 3.45
   and 4.62 scaled by 64.1/72.93 [I, unstated]. Arithmetic: Paris 1280
   64.1 − 36.5 + 2.4 to 8.9 = 30.0 to 36.5, right. 2048²: 77.0 − 38.7
   + 2.7 to 9.2 = 41.0 to 47.5, right. Tiger: 2.691 − 0.347 − 0.449 +
   0.20 to 0.45 = 2.095 to 2.345, so 2.10 to 2.35, not 2.08. The 2048²
   removal (43.9) includes pf1's "allocation and free inside
   `request`" (2.61). The 1280 list has no such term, so one of the two
   is inconsistent. Neither counts the new flat-map probe per fill per
   frame (the layer's maps cost 6.6 ms in pf1). The base 64.1 is
   o3-bench's; `tile-sizes.md`, the cited source, gives 63.9.
10. **Should fix. "Count" assumes one queue.** Under Q7 the flat and
    prepared queues cut chains separately. A frame mixing them makes
    c_p + c_f chains, not c_f, so 1 + 4·c_f + 20·(c_p + c_f − c), and
    D-84's ⌈ΣP / 2^21⌉ becomes a sum per queue. Deep zoom (29 of 31
    fills on R19, 2 flat) likely goes from 1 chain to 2, about 0.3 ms
    against its "about 3 ms less", which also has no basis stated
    (`b0b8209` said `transformed_box`).
11. **Should fix. Undefined in a Must pass or a test surface.** g3's
    "kernel loop audit" names no test: none exists in
    `spinext-metal/tests`, and `gpu_bounded_loops.rs` stays untouched.
    Also undefined: whether `FlushLog.chains` and `dispatches` include
    flat chains; `bench_flat_fills`' two views (zoom A and B?);
    `ArenaLog`'s units (words is the capacity?); "e (0 when h = 0)",
    a requirement or a description (the skeleton tests it as a
    requirement, `flat_validate.rs` "e = 1 with h = 0").
12. **Note.** The Summary's "80 bytes per fill" leaves out the 32-byte
    `BatchFill` the per-frame section adds (112).
13. **Note.** A current level's flats are kept "culled or not" until the
    level changes, so a scene whose paths churn grows the arena without
    bound. A failed `make` in `request_flat` is not remembered, so the
    path is flattened again every frame.
14. **Note.** `FlatRow` has an MSL twin with `long` fields at byte 32.
    Nothing like `layout!` checks it (`tests/layout.rs`). The model's
    equality catches a mismatch, but only at g3.

### The skeleton against the text (for the next test pass)

- `FlatFigures {}` and `PlacedBounds {}` are empty and derive
  nothing (`flat.rs` in the side tree). The text gives 13 and 6
  fields and their derives.
- `piece_bound` and `item_bound` are missing, and so is `FlatStore`
  in `flat_renderer.rs`.
- The `flat_bytes` doc says "not yet specified". It is 8·n +
  4·subpaths.
- The core functions, the new errors' `Display` and
  `Layer::begin_frame` use `todo!`, but g1-t's Must pass says "fail at
  `unimplemented!` only".
- The shared cases sit in `spinext-simd/tests/flat_renderer.rs` (and a
  copy in metal). The text puts them in testkit `flat_renderer.rs` as
  `FLAT_SEEDS` and `check_flat_{uploads,errors,rasters,frames,all}`,
  called from both `cpu` and `simd`. There is no `cpu` test file.
- The layer has only `begin_frame`. Missing: `level()`, `Flats`,
  `FlatRef`, `Make`, `request_with`, `commit_flat`, `release_due_flat`.
  The test file is `layer_levels.rs`, not `flat_layer.rs`. Its header
  says the new layer's level is undefined (it is `None` now), and its
  tests promote the level by `commit` (finding 5a).
- `FlushLog` gained only `bound_overflows`. The text also adds
  `flat_fills` and `flat_chains`, and finding 1 moves the counter out.
- `gpu_flat_renderer.rs`'s header places the overflow tests in
  `gpu_bounded_loops.rs`; they are now `gpu_flat_bounds.rs`. It says
  the model, the hooks and the Tiger/Paris loader are unnamed; they now
  are (`model_flat.rs`, `gpu_flat_stage.rs`, `gpu_flat_bounds.rs`,
  `gpu_flat_scenes.rs`). Its corpus check of `bound_overflows` belongs
  in `gpu_flat_bounds.rs`.
- `flat_validate.rs`'s header says the fields are unnamed. Add the
  figures, P, I and `PlacedBounds` by hand (finding 6).
- In `spinext-cpu/src/lib.rs`, `spinext-simd/src/lib.rs` and
  `renderer.rs`, the new `impl FlatRenderer` was inserted between
  `impl Intermediates`'s doc comment and its impl. That comment now
  documents the wrong impl.

### Checked and found right (fourth pass)

- Every figure against `gpu-transform-experiment.md` and
  `g0-counts/counts.tsv`:
  - Σ P, Σ P', pieces today and chains 1/1/1, 2/3/2 and 3/5/4.
  - The P to actual ratios: 5,898,003/3,050,806 = 1.93;
    9,268,210/6,053,386 = 1.53; 352,017/198,835 = 1.77;
    648,353/439,393 = 1.48.
  - The largest per-fill ratios 10.5 to 11.5 and 2.2 to 3.5.
  - Candidates: within 2 at zoom; rotate-B 1.79%, 2.49%, 4.65% and
    5.99%.
  - Culling 50,620 and 182 kept either way. Norms and levels.
  - The sweep at 46.7 against 23.3 ms.
- One more chain against `g0-chains/compare.tsv`: Paris 37,732 to
  38,043 (the medians 37,784 to 38,010) and Tiger 2,698 to 2,957 µs.
  `second-preparation.md`'s u1 rows: 13,212, 12,814, 347, 449,
  1.7 ms, 0.21 ms, 1.094. `tile-sizes.md`: 2,691 and 77,023.
- The bounds arithmetic: 2^21 = 2,097,152 gives chains ⌈1.45⌉ = 2,
  ⌈2.81⌉ = 3, ⌈2.89⌉ = 3, ⌈4.42⌉ = 5, ⌈1.97⌉ = 2, ⌈3.41⌉ = 4.
- `FlatRow` is 80 bytes under `repr(C)`: 8 u32s, then i64s at 32.
- `FlatFigures` carries every field `place` reads (`flat.rs`
  457-547), so `place_figures` can take its body.
- `BatchFill`'s box semantics (`layout.rs` 963-973) match
  `PlacedBounds`. `segments_of` and `segment_items` are public where
  the text says (`model/rasterize.rs` 26, 675; `model.rs` 288-300).
- `poll_flushes` (1991) and render's call (2156) are as cited, and
  there is no `impl Drop` in `spinext-metal/src`.
- The skeleton's `FlatRenderer` and `FlatId` match "The API" exactly.
  Its error variants match, and its by-hand cases (G6 at 2^63 − 1 and
  2^63, corners at 2^20 and 2^20 + 1, n = 0) agree with the text.

### Not checked (fourth pass)

- The rest of the side tree's test bodies line by line, and whether
  the skeleton compiles.
- pf1's 1280 × 800 table for the "allocation in `request`" term
  (finding 9).

### Verdict

g1-t can finish, and g1 can be built, from the document once findings
6 and 7 are settled. Core's definitions (figures, validators, P, I,
errors, trait, store) are complete and consistent with the code. g2-t
and g2 onward should wait for findings 1 to 5. As written, two agents
would lay out the model's tables differently. The overflow counter's
tests could pass without the words ever being read. g2 cannot be built
as "files only". The layer tests rest on an undecided `commit`.

## Fifth pass

Revision `d998422` against `b71332c` (`design/017` only). Read only;
line numbers are the document's at `d998422`. The side worktree was not
read.

### The fourth pass's findings

Of the eleven must-fix and should-fix findings, 9 are settled, 2 are
partly settled and none is unsettled. Notes 12 to 14 are settled too:
112 bytes at line 15; the churn and the forgotten failures are under
"Not known", 1140; the `size_of` check is at 789.

- 1 (where the overflow count lives): **settled**, 312-343 and 814.
- 2 (the model's layout): **settled**, 753-779. The layout and the
  worked example are exact.
- 3 (g2 is not "files only"): **settled**, 298 and 952.
- 4 (guards and the reserve): **settled**, 802-812 and 831-838; the
  mutations at 1036-1043.
- 5 (the layer): **settled**, 627-675 and 1025-1030.
- 6 (P and I exact): **settled**, 1005-1012.
- 7 (exhaustion and "retains nothing"): **partly**. `flat_store_mut`
  (878) and "consecutive" (869) are fine. But the twin renderer (871)
  cannot be passed: `check_flat_errors(r: &mut dyn FlatRenderer)`
  (859) takes no twin. Add `twin: &mut dyn FlatRenderer`, or a
  factory, to it and to `check_flat_all`.
- 8 (Q4's criterion): **settled**, 1096-1103 and 1126.
- 9 (labels on the expected gains): **partly**, 959-990. Two labels are
  still wrong. "Two chains 0.6 ms [M]" (2048²) is [I]: g0 timed one
  chain, at 1280 × 800 only. "pf1's 2048² terms, 43.9 ms [M]" includes
  "about 4" for `transformed_box`, which is [I].
- 10 (the count with two queues): **settled**, 345-357 and 982-986.
- 11 (undefined names): **settled**. The audit at 953, `FlushLog` at
  828-830, the views at 896, `ArenaLog` at 820-825, and e = 0 at 119.

### New findings

None blocks the build.

1. **Must fix before g1-t finishes (g1's shared cases).** The
   `check_flat_errors` and `check_flat_all` signatures, above.
2. **Should fix.** The two labels above. Also, the 1280 × 800 terms
   are scaled by 64.1/72.93 while the base is now 63.9 (a nit). The
   flat-map probe's lower end, 1.0 ms, has no stated basis.
3. **Note.** "The two queues together make at most one chain more than
   one queue would" (351) holds for ⌈a/C⌉ + ⌈b/C⌉ ≤ ⌈(a + b)/C⌉ + 1.
   `plan_flush` packs whole fills greedily and also cuts at 45 bits of
   key widths. Mark it [I].
4. **Note.** `force_flat_reserve(pieces, items)` takes two `u32`s, but
   its comment says "[u32::MAX; 2] restores" (812). Write "(u32::MAX,
   u32::MAX)".
5. **Note.** The 2048² range adds no GPU time for the extra segments.
   It was measured unchanged only at 1280 × 800 (`gpu_cb_plain`
   0.983).

### The five points checked

- **(a) The overflow count.**
  - A `u64` since creation, read through its own hook (814), not
    `FlushLog`.
  - The words are read at `poll_flushes`, at `flush()` and every
    `sync_pool` after its wait (`wait_flushes` precedes the read,
    `renderer.rs` 1971-1977), and at `Drop`.
  - The words are counted and forgotten before the panic, so neither a
    later poll nor the `Drop` reports them twice.
  - On a thread already panicking, `Drop` counts and does not panic.
  - The test that fails if nothing reads the words: a forced overflow,
    then `flush()` panics with the message and `bound_overflows()` = 1
    (one non-zero word for one chain, bits 0 and 1 together).
- **(b) The layout and its worked example**, by hand.
  - Arena: the square's 8 point words and its end 4 (words 0 to 8). The
    `MoveTo` takes no words. The triangle's 6 point words and its end
    3 (words 9 to 15). 16 words in all.
  - Rows: ends 0 + 8 = 8 and 9 + 6 = 15. Dense 0 and 4.
  - Chain 1's `segment_base` = ⌈4/64⌉·64 = 64, and its `item_base` =
    ⌈7/32⌉·32 = 32.
  - Bounds: chain 0's item bound 7 + 0 = 7, piece bound 15 + 0 = 15.
    Chain 1's are 6 and 18.
  - Lengths: slots 64 + 3 = 67, items 32 + 6 = 38.
  - The square's counts are 0, 1, 0, 1: the two horizontal segments
    give none, and each vertical span of 10 crosses no multiple of 32
    (M = 0, 1 cell). So its items are (1, 0) and (3, 0), with a total
    of 2 and `RC_ITEMS` min(2, 7) = 2.
  - Everything matches.
- **(c) The guards and the reserve.** Every buffer of
  `run_flat_stage` gets 64 guard words past its used length. The
  forced cases use one chain, so the item reserve is the used length
  and an overrun lands in guards. The hooks validate first (797-799).
  A clamp is mutated only in the model. No kernel runs with a clamp
  removed or weakened, and every index stays in its buffer, as the
  fourth pass argued.
- **(d) The expected-gain ranges.**
  - Paris 1280 × 800: 13.2 + 12.8 + 3.1 + 3.0 + 4.0 = 36.1, and 63.9
    − 36.1 = 27.8. Then 27.8 + (2.0 + 1.0 + 0.3 + 0.1) = 31.2 and 27.8
    + (7.6 + 3.3 + 0.3 + 1.0) = 40.0. Right. The scalings 3.5, 3.45 and
    4.62 × 0.879 give 3.08, 3.03 and 4.06.
  - Paris 2048²: 43.9 − 2.6 − 5.2 = 36.1, and 77.0 − 36.1 = 40.9.
    Then 40.9 + 3.7 = 44.6 and 40.9 + 12.5 = 53.4. Right.
  - Tiger: 2.691 − 0.347 − 0.449 = 1.895, plus 0.20 to 0.45, gives
    2.095 to 2.345, so 2.10 to 2.35. Right.
  - Deep zoom: 3.54 ms of `transformed_box` (pf1 deep-zoom table),
    about 3 of it, less 0.3, gives about 2.7. Right.
  - The labels are as in finding 9 above.
- **(e) The exact P, I and box values**, from the definitions.
  - The square has n 4 and L 20, 20; the triangle has n 3 and L 128,
    128.
  - Under 2^39·I:
    - Square: P = ⌈40/32⌉ + 1 + 12 = 15; I = ⌈40/256⌉ + 1 + ⌈36/8⌉ =
      7; box 0, 0, 1, 1.
    - Triangle: P = 8 + 1 + 9 = 18; I = 1 + 1 + 4 = 6; box 0, 0, 3, 3
      (64 div 32 = 2).
  - Under 2^40·I with X = 2q_x + 5 and Y = 2q_y − 40 (checked through
    the vertex rule):
    - Square: P = ⌈2.5⌉ + 1 + 12 = 16; I = 1 + 1 + 5 = 7. X 5 to 25
      gives column0 0, columns 1. Y −40 to −20 gives −2 and −1, so
      row0 −2, rows 2.
    - Triangle: P = 16 + 1 + 9 = 26; I = 2 + 1 + 4 = 7. X 5 to 133
      gives columns 0 to 4, so 5. Y −40 to 88 gives −2 to 2, so 5.
  - All agree with lines 1005-1012.

### Passages that could be cut (no definition lost)

1. "Context" (68-85): its u1 and pf1 figures are restated, with
   labels, in "Expected at g7".
2. "The experiment before the build" (about 837-843): it repeats the
   Summary, "Count", "Measured" (379-386) and Q4.
3. "Byte equality", the bullet "The level is part of the input": it
   repeats "Levels in the layer".
4. "Alternatives considered": it restates Q3 (b) and (c), Q7 (b) and
   the CPU's fill indices, all decided in the body.
5. The owner questions Q1 to Q3 and Q5 to Q7 could become one line
   each (option and pick), since each section's Conclusion already
   argues the pick.

### Verdict (fifth pass)

g1 (core, `cpu`, `simd`) may go from the text once the
`check_flat_errors` signature takes a twin; that is a one-line change
for the g1-t finish. g2-t and g2 may go as written. The model's layout,
its worked example, the counter and the reserve are now unambiguous.
