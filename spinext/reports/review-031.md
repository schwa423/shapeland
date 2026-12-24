# Review of design/031 (the next detail level made ahead of the zoom)

Reviewed: `design/031-spinext-level-ahead.md` as committed at `ffed522` (Status: In review, 472
lines), by `spinext/steps/r031.md`, against design/012, 017, 018, 027, D-40, D-57, D-93, D-96, D-121,
D-125, `spinext/steps/ahead0.md`, the findings (`research/spinext-cpu-frame-cost-findings.md`), PF3,
and the code of `spinext-retain`, `spinext-core`, `spinext-metal` and the demo. Reading and small
arithmetic only; nothing built, tested or timed. Marks: [R] read, file and lines under
`spinext/crates/`; [M] measured, committed; [C] computed here; [I] inferred here. "Line n" is the
design's.

## (a) Verdict

**Not ready: 6 must-fix, 9 should-fix.** The idea holds. I found no use after release, and
flattening ahead gives the bytes of flattening at the crossing. But:

- **1b as written never uploads anything on Paris in the window** (M1), and at ordinary zoom speeds
  it would not finish if it did (M2). The Summary's 22 to 25 ms is therefore not what a user gets.
- **A result at the wrong level changes pixels** instead of being harmlessly refused (M3).
- **"A wrong guess never costs more on the frame" is false** in four places (M4) and in memory (M5).

| Pick | Stands? |
|---|---|
| Q1 the layer infers the motion | yes, with S1's two repairs |
| Q2 last half octave | for 1a, yes; for 1b, no (M2) |
| Q3 any core, one thread | yes, but the owner must be told that it narrows D-125 too (S5) |
| Q4 no thread, no slices of flattening | yes |
| Q5 256 KB a frame, 0 after a late frame | **no** (M1, M2) |
| Q6 what goes first under a cap | **no**: nothing implements it, and the cap stops 1a on Paris (M5) |
| Q7 1a judged, then 1b | not if design/027 is accepted (section (d)) |
| Q8 stops | 15 ms yes; 5 ms has a wrong reason, and the rescue clause does not fit design/027 (S4) |

## (b) Must fix

### M1. The late-frame rule switches 1b off on the scene it is for (lines 33-34, 46, 186-189)

The caller passes a budget of 0 "when its last frame ran past its interval". The window asks for
120 Hz [R, `spinext-timing/src/window/mod.rs` 59; `demo/window.rs` 912], 8.3 ms. A steady Paris zoom
frame is 25.3 ms [M]: past the interval at 120 Hz and at 60 Hz. Every frame of the approach is late,
every budget is 0, and the crossing is 1a's. The timing group would not show it: `uploaded` is filled
before the timed frame, and `approach-slice` has a slice in each frame by construction (lines 291,
295). 1b would pass la5 and do nothing in the window.

**Fix.** State the rule against the frame's own recent time, not the display's interval: for example,
a slice is allowed when it adds at most x% to the last frame, or when the frame without it already
missed the interval by more than the slice. Add a test of the caller's budget rule with frames of
25 ms at 8.3 ms, and a block that uses the real rule (M2).

### M2. The slices do not fit in the lead time at ordinary zoom speeds (lines 26-27, 113-126, 181-185)

Paris needs about 40 slices (18 with design/027) [C]; the design says 42 and 19. The approach is half
an octave, less the frames in which the lender works. At 25.3 ms a frame, on a performance core [C]:

| Zoom a frame | Time for a doubling | Frames in the half octave | Uploaded at the crossing, without / with 027 | Upload left in it, ms |
|---|---|---|---|---|
| 0.5% | 3.5 s | 69 | all / all | 0 / 0 |
| 1% | 1.8 s | 35 | 80% / all | 4 / 0 |
| 2% | 0.9 s | 17 | 38% / 83% | 13 / 1 |
| 3% | 0.6 s | 12 | 23% / 50% | 16 / 4 |
| 5% | 0.36 s | 7 | 13% / 28% | 18 / 6 |
| 10% | 0.18 s | 3.6 | 3% / 6% | 20 / 8 |

So line 184's "a zoom of 1% a frame gives 35 frames; a faster one finishes the rest at the crossing"
is already false at 1%, by its own 42. A doubling in under a second is an ordinary pinch [I]; there
1b is 1a plus a few ms. The first table row of section 1 ("steady zoom: crossing short") holds for 1b
only below about 1% a frame.

Nor would a run find this out. The proposed kinds use the views of the existing crossings, which are
a jump by 4 in one frame [R, `workloads/bench.rs` 245-249; `workloads/crossing.rs` 18-26], the very
motion the design calls a non-goal (lines 90, 125). No block has the trigger, the thread and the
crossing in one sequence.

**Fix.**
1. Put the table above, or its like, in the Summary: the gain as a function of zoom speed.
2. Size the slice from what is left and the frames left (both known from the norms), under a stated
   ceiling; or start inward work at −1.0, where every inward crossing lands (twice the lead, more
   wrong guesses); or both.
3. Add a kind `through` to la3 and la5: a smooth zoom through one edge in each direction at 1%, 3%
   and 5% a frame, with the real thread, the real trigger and the real budget rule. Report the longest
   frame and the median of the ten before it. That row, not `ready` or `uploaded`, is the claim of the
   Summary's first paragraph and should carry the stop.

### M3. A ready path at another level is not refused harmlessly: it is drawn by R19 (lines 154-158, 223-225)

The design relies on `request_flat_checked` refusing a witness at another level. It does refuse, with
`InvalidFlatPath` [R, `spinext-retain/src/layer.rs` 108-112]. But the demo's closure turns *any* error
of that call into "no placement", counts the fill as refused and prepares it by R19 [R,
`demo/frame.rs` 1086-1112]. R19 and R19b do not give the same segments in general, so the pixels, the
`refused` count and the raster's kind all differ from today's.

Two ordinary sequences reach it:
- **A jump.** Level 2, level 4 ready in the vector, then one frame to a norm that needs 8. Every ready
  path is handed over at 4 and refused.
- **A cancel, then a job the other way.** A cancel sets a flag (line 153); only a clear raises the
  generation (line 223). The old job's last chunk arrives under the same generation and lands in the
  new job's vector.

The vector is also "indexed like its resolved instances". `Resolved` is built again whenever the scene
differs [R, `demo/frame.rs` 972-980, 396-423], without a clear, so an index can then name another path.

**Fix.** In `make`, hand a ready path over only if (1) its level equals the closure's level bit for
bit and (2) the geometry pointer it was made from is the instance's present one (`Arc::ptr_eq`; the
job holds the pointer, so the address cannot be reused); else call `flatten`. Every job, not only every
clear, gets its own number and its own cancel flag, so that a new job cannot clear the flag before the
lender has seen it. A result that is an error counts as not ready. Say that the refusal in the layer
is a last check and never expected. (2) also makes an edited path safe in 1a without the caller
"bumping" anything (lines 233-236). Tests: both sequences above; an instance inserted in mid-job.

### M4. "On the frame: nothing" (line 133) is false at four moments

All on the frame's thread, for Paris without design/027. None is in the Summary's cost line ("one
poll a frame"), and none is timed by a proposed kind except by chance.

| Moment | Work | Size |
|---|---|---|
| the job is submitted | a cull of 50,620 boxes and a list of 50,620 cloned pointers (an atomic each, on scattered allocations) | about 1 ms [I] |
| chunks are taken | "whatever chunks have arrived ... into a vector": a `CheckedFlat` is about 250 bytes [C, `spinext-core/src/flat.rs` 29-48, 608-639], so 13 MB moved into 13 MB of new memory. The lender needs one Paris frame on a performance core, so all 99 chunks can arrive at one poll | 2 to 4 ms [I] |
| cancel, 1a | "freed with the vector at ... the cancel" (line 230): about 100,000 vectors freed | 3 to 5 ms [I] |
| cancel, 1b | per flat: a removal from the tree `flat_segments` [R, `layer.rs` 467-475], a retiree, a `release_flat` with two hash lookups [R, `spinext-metal/src/flat.rs` 360-372]. All fall in one build, since the demo never calls `issued` and every retiree is due at once [R, `demo/frame.rs` 712-717] | several ms [I; PF3 has 6.6 ms for the same tree's inserts] |

The prediction "`approach` under 0.3 ms" would fail on its first or second frame, or pass because a
median hides them.

**Fix.**
- Submit one shared pointer to the resolved scene plus the view's rectangle and matrix; the lender
  culls. O(1) on the frame.
- Keep chunks as they come (99 pointers) and find a path by chunk and place; move nothing.
- A cancelled or used-up job goes back to the lender to be freed.
- In 1b, bound the releases a frame as the uploads are bounded; keep the ahead level's segment counts
  in its own map, so that dropping it is not 50,620 removals. An ahead flat no fill has named needs no
  tag.
- Report the *longest* frame of the approach, not only the median, and add the cancel frame as a kind.
- Rewrite lines 14-16 and 133-137: "at most x ms, once per approach".

### M5. Memory: 1b does raise the arena's peak, and the cap stops 1a (lines 31-34, 240-257, 343)

*The arena.* Lines 251-253 say 1b "does not raise" the peak. It does [C, from `ArenaBook`]:
- A released path's words are holes; nothing is reused until a compaction; a compaction runs only at a
  flush and only when holes exceed live words [R, `spinext-metal/src/flat.rs` 374-378;
  `renderer.rs` 2017-2022]; capacity doubles and never shrinks [R, 313-319, 591-598].
- Paris with two levels held: 16.6 MB live. One approach adds 10.6: 27.3, within 32 MiB (33.5 MB).
  Cancel: 10.6 of holes against 16.6 live, so no compaction. A second approach: 37.9, past capacity.
  **The arena grows to 64 MiB for good, on steady frames, by a pinch that swings twice inside one
  band**, a motion that uploads nothing today.
- The same with a jump: "retired before that crossing uploads" (line 245) frees no words before the
  upload, so four levels lie in the arena. It also breaks `commit_flat`'s promise that an error leaves
  "every state as before" [R, `layer.rs` 625-629]: a retirement cannot come before the uploads succeed.
- A later flush then compacts on a steady frame: 17 MB copied and up to 70,000 records visited. This
  is a fifth case for M4.

*The heap.* A cap of 16 MB (line 254) and 1a's own heap of 10.2 + 15 = 25 MB (line 249) do not fit
together: without design/027 the job stops at about 63% of Paris if heap bytes count. The rows "46 to
52 ms" assume all of it. The design does not say which bytes count.

*The pressure order* (Q6, lines 256-257): no text says what "pressure" is or what measures the sum of
the three. Retiring the kept level under a budget is an alternative design/018 rejected ("the layer has
none"), and shared paths have design/027's own rule.

**Fix.** Say what a cancel does to the arena, by one of: the flats stay held after a cancel until the
level changes (then a second swing costs nothing; memory is one level, honestly stated); or the ahead
level's words are the arena's tail and a drop moves the end back when nothing was appended since.
Correct lines 251-253 and row 343, and add the two-swing sequence to la4's tests with its capacity.
Let the cap count one stated thing. Cut Q6 to "each has its own cap; a job stops at the ahead cap".

### M6. The table for design/027 on is not today's design/027, and the job it lists is too small (lines 26-29, 81-83, 132, 276-279)

- **"With design/027 on, only paths with curves."** A path without curves is held only after it has
  been *shown* once. On the way out, the paths coming into view are the ones never shown. After view B
  only, 21,124 curve-free paths of view A are not held [C, design/027's counts] and would be flattened
  inside the crossing frame. The job must be "every path in the predicted view that is held neither at
  the target level nor shared", the curve-free ones made at the shared level.
- **The row "view shown before" is design/027's best case**, reached after a zoom past 7.5 times home.
  Its ordinary outward row (73.2 to about 59 to 62) is missing.
- **D-121 is not reflected.** The form in which the caller sorts paths "does not enter `spinext`"; only
  a form in which the layer finds curve-free paths by itself may. The caller then cannot make the list.
- **The figures do not follow from section 6.** With 027, 1b moves 5.9 to 9.9 ms more than 1a (lines
  266-268), but the Summary has 11 to 17 (33 to 42, down to 22 to 25). Taking everything section 6
  moves off 42 to 50 leaves about 29, not 22 to 25; without 027, 72.8 − 44.2 = 28.6 [C]. The missing 4
  to 7 ms are the row "not in a row" and the waiting. The 22 to 25 rests on the returning block alone.
  That is a fair ceiling, but then it is a measured difference and not the sum of the rows; say so.

**Fix.** Three regimes in the table (without 027; with it, new paths; with it, paths shown before),
each marked as resting on design/027's *predictions*. Give the two ways to the 1b figure. Put the
question "which paths are missing" to the layer: `Layer::ahead_missing(path)` or the like, asked by
the lender's result handling or at listing.

## (c) Should fix

- **S1. The trigger at its edges (lines 105-126).**
  - *After an outward crossing* the norm is at the very top of the new band (position 0). One rising
    frame starts a whole-level job for 2ℓ with no lead. And line 123 is false in that direction: from
    level 8, norms 1.9 then 2.1 give 2 and then 4, cold, with 8 retired; that is design/018's own
    sequence, by `begin_frame` [R, `layer.rs` 522-534]. A pinch that hovers at an outward edge pays two
    long frames today, and here too. Correct the row and add it to la1.
  - *"Rose"* on two f64 norms: a rotation at fixed scale changes the last bits of ‖L‖_F, so a spinning
    view above −0.5 can start a job. Require a rise of, say, 0.05%.
  - *A stop.* A zoom that rests at −0.4 holds the level for as long as the view stands; the window
    draws no frame then, so nothing ends it. Say so in "What it costs", or drop it after a time.
  - *A scene change.* `take_all_flats` and `forget_all` must forget the last two norms, or the first
    frame of a new scene is compared with the old one's.
  - *30% a frame* leaves 1.3 frames: at best one frame of lead. "Ready in part" is generous.
- **S2. Whose norm counts, two layers, two scenes: not answered.** One norm, the largest, sets the
  level of every path of the layer. In the demo all instances share it; in a scene with several scales,
  one element that is enlarged (a card opening) moves the level of everything, and the job makes a
  whole level for its sake. Today's crossing does the same, so it is no regression, but it belongs in
  Portability with the word "one scale per layer assumed". One lender and two layers: say whether jobs
  queue, and that the cap is per layer.
- **S3. The interface has gaps.** `upload_ahead` returns `usize`, but `upload_checked` and `flat_bytes`
  return errors [R, `spinext-metal/src/renderer.rs` 3936-3990]: it needs a `Result` and a rule for what
  stays held. There is no call to drop the ahead map, which a cancel, an edit (line 236) and the cap
  need. Who drops it, the layer at a commit or the caller, is not said. When the lender dies of a
  panic, a submit must fall back to today's frame. The lender's end at window close is not described.
- **S4. The stops.** "5 ms with design/027 is half of 1a's low estimate" (line 454): the low estimate
  is 6.8 to 7, its half 3.4. Set 3.5 or give the real reason (5 is a sensible floor). The rescue clause
  ("`uploaded` more than 15 ms below `ready`", line 347) is the figure for no 027; with 027 the
  expected gap is 6 to 10 by the rows, so it can never save 1b. `ahead0` fixed 15 ms beforehand with no
  027 case; say that this design changes that rule.
- **S5. The decisions it touches.** D-125's words are "drop the multithreaded flattening"; the header
  names D-40 and D-57 only. A thread that flattens needs D-125 narrowed in so many words, since the
  owner decided it the same day. D-57 was amended by D-93 and D-96, and h3 then dropped: say which text
  is being amended. design/012 "Threads for flattening" says "no flattening threads now", and that when
  they come the *layer* runs them with a deadline passed through; line 308's "design/012: nothing" is
  wrong. design/027 is amended too (`take_all_flats`' order, its non-goal, the cap). The narrowing of
  D-40 to threads a frame waits for is right and well argued.
- **S6. "A frame never waits for the thread"**: no lock of the design's own, agreed. The allocator is
  shared: 100,000 allocations on the lender while the frame allocates [I]. `approach` will show it;
  name it under "Not known".
- **S7. The inward job is larger than the crossing needs.** The paths in view half an octave early cover
  up to twice the area seen at the edge. The outward job is culled to the edge; do the same inward (the
  centre of the zoom is known from two views), or price it.
- **S8. `wrong` times only the crossing after it.** Today's reversal at levels kept 2 and the frame of
  the cancel itself are the ones that would show M4 and M5.
- **S9. Not on Tiger.** In the window Tiger's strokes are outlined again, and the stage cleared, each
  time the scale passes a power of 16 [R, `demo/window.rs` 703-731; `demo/scenes.rs` 215-232], so a
  level made ahead is thrown away there. One sentence.

## (d) The questions of the brief

**Is 1a worth building if design/027 is accepted?** Not as a thing to ship. 7 to 11 ms off a frame of
42 to 50 leaves one of 33 to 42 among neighbours of 25: still a visible hitch, for a thread, a queue
and one more level of memory. Its code (thread, trigger, handover) is what 1b stands on, so 1b cannot
come first without it. So:
- Let `ahead0` decide *before* la1, with both kinds. Build nothing if `uploaded` is not within 3 ms of
  the returning crossing.
- With design/027 accepted: one step judged on `through` (M2), la3 kept as a check for harm only.
- Without it: the order as written is right; 1a is the larger half.
- If no budget rule finishes the upload at 3% a frame, 1b is not worth its map, and with design/027
  the whole design is then not worth building.

An option the design does not weigh: the lender also makes the arena's words. Today the frame's thread
builds two vectors a path and copies them [R, `spinext-metal/src/flat.rs` 422-442, 523-526]. If the
lender hands over one block of words for a chunk, the slice is one copy and the map inserts. It changes
`FlatRenderer`, and q5 gained nothing from a nearby change, so it is a question for after `ahead0`.

**If `ahead0` finds the split the other way** (upload dearer than flattening): 1a fails its 15 ms and
the rescue clause sends it to the owner, which is right without design/027 (S4 for with). Q1, Q3 and Q4
do not depend on the split. Q5 does: 16 ns a segment becomes, say, 24, and M2 gets worse by half. The
fit of the two cold blocks (120 ns a path, 6 ms in all) already contradicts PF3's 9.7 ms of inserts, so
one of the two is wrong today; the design says so (line 271), fairly.

**One sitting?** 472 lines is too long for what it decides. Cut:
- "Alternatives": the first entry to three lines (outward it depends on the thread; inward G2 refuses).
- "Questions for the owner": fold into the Summary's table as a third column, "gives up".
- "Portability": the phone item to two sentences; it is all unmeasured.
- Section 6: keep the table, drop the prose repeated from the Summary.
- "Not known": drop what "Predictions" already says.
- All 1b detail (section 3, la4, la5) to a page of its own: approval does not cover it (line 460).

That gives about 300 lines.

## (e) Checked and found right

- **Pixels, given M3.** `flatten` reads the path, the rule and the level only, and `CheckedFlat::new`
  adds figures computed from its output [R, `spinext-core/src/flat.rs` 238-442, 676-748, 964-970]. The
  view's matrix enters at `place_figures`, in the frame, as today. A view that moves between job and
  crossing changes which paths are wanted, never what they hold.
- **1a's flat ids and bytes equal today's**: uploads are made at commit in request order [R,
  `layer.rs` 642-652].
- **The next level's rule** (lines 101-104): inward 2ℓ; outward ℓ/4, or a held ℓ/2. Checked against
  `begin_frame` with every kept level a factor of 2 or 4 away [C].
- **No use after release.** A released record stays until no queued fill names it [R,
  `spinext-metal/src/flat.rs` 383-386]; an upload writes past every range a command buffer reads, and
  growth goes to a new buffer [R, 503-528]. Uploading between frames is safe.
- **No stale result after a clear**, given one number per job. A thread that never answers costs
  today's frame and one job's memory.
- **A dropped or re-added path**: not asked for, or asked for with the same content; safe with M3's
  pointer test.
- **The placing loop is untouched**: only the miss closure changes. The lesson drawn from h3c is right.
- **Citations**: every file and line I followed in `layer.rs`, `flat.rs` (both) and `frame.rs` says
  what the design says. The base figures (72.8, 41.9, 21.7, 19.2, 25.3; 68.1, 18.7, 38.2, 11.1) match
  `j7-direct`.
- **Existing tests unedited**: plausible, since every new path is behind a setting that is off.

## (f) Not checked

- Every ms figure in M4 marked [I]: sizes and counts are read or computed, the times are guesses.
- `ahead0`'s code and design/027's timing: no result was in the tree.
- How many Paris paths are in view at a real edge (norms 2 and 0.5); the blocks show norms 1.065 and
  4.26 only.
- How the allocator behaves with a second busy thread, and where a thread at utility class runs.
- The full text of design/013 and design/015; I searched both for threads only.

# Second look (the revision at `60db0cd`)

Only what changed since `ffed522`, 353 lines now. Same limits: read and computed, nothing run.

**Verdict: much better, and short enough for one sitting. M1, M2, M4 and M6 are closed; M3 is closed for
results on the heap but not for the uploaded map; M5 is closed. Three new must-fix items (N1 to N3), each
a rule of a few lines; none moves the picks. With them in, it is ready for the owner once `ahead0` and
design/027's verdict are in.**

| Item | State |
|---|---|
| M1 late-frame rule | closed: the budget follows the frame's own time, with a test at 25 ms on 8.3 ms |
| M2 lead time | closed: a table by zoom speed, a sized slice, `through` carries the stop. N1 and N2 are its new edges |
| M3 wrong level or path | closed in `make`, given P1; **open for the uploaded map** (N3) |
| M4 cost on the frame | closed for submit, poll and cancel; one release is misplaced (P2) |
| M5 memory | closed: lasting and peak are now told apart, and both are right (below) |
| M6 design/027 | closed: three regimes, D-121's form, unseen curve-free paths included |

## New must-fix

**N1. The job is culled to a view guessed a whole octave early, and nothing renews it** (section 1,
"The predicted view", "Nothing starts for a level already held"; first row of the motion table). At the
start the edge's view is half as wide as the present one, about a centre taken from two frames. A pinch
that drifts, or a pan between two zooms, ends elsewhere. The level then counts as held, so no second job
starts and the crossing misses what was not made: up to today's long frame. The same after a cancel
half way: the level is held in part, and the text does not say whether a second swing completes it
("costs nothing more" and "nothing starts" suggest it does not). My S7 asked for the cull without
seeing this at a full octave.
*Fix.* "Held" means held for the predicted view. Keep the rectangle a job was culled to; when the
predicted view leaves it, or the job was cut short, submit another job at the same level, and let the
lender skip what it has already made. Inward, make the predicted view first and then the rest of the
present view, as the budget allows. Add to `through` a zoom that drifts, and "zoom in a little, pan,
zoom in".

**N2. Both starts meet at −1, with nothing between them** (section 1, "Start", "Cancel"). Inward starts
above −1, outward below it, and a changed target cancels. A pinch that hovers at −1 therefore starts a
whole level's work at each turn; "a tremble of ±3% starts one job" fails there. −1 is not a rare
place: Paris's home view is at −0.91 [C]. (After an inward crossing it is harmless: the outward target is
the kept level.) The same meeting point loses the upload: "a second target in the same band is flattened
ahead but not uploaded" (section 5), so a nudge in from home, then a zoom out, crosses with the copy and
inserts still in the frame, about 49 ms and not 29 without design/027 [C, section 6's rows]. Neither the
Summary nor the motion table says so.
*Fix.* Once a target is chosen, change it only after half an octave the other way (the cancel rule
already has that distance: drop "or the target changes" inside it). Put the second-target case in the
motion table with its figure, and either accept it openly or release the first level in slices by
`drop_ahead` and upload the second, at the price of the peak in section 5. Test the tremble at −1.

**N3. The uploaded map has no test for a changed scene, and none for a path already held**
(sections 2, 3, 5).
- The handover tests protect `make`. A path in the ahead map is a *hit*, so `make` is not called. A fill
  replaced in place under its id (which `Resolved` is written to notice [R, `demo/frame.rs` 335-342])
  shows its old outline after the crossing; today a new level flattens it afresh. The sentence that made
  this the caller's contract is gone from the revision.
- `upload_ahead` does not say what it does with a path the target map or the shared map holds already.
  The lender's mirror can lag behind a commit, and N1's second job repeats paths. An insert over an entry
  loses the old flat's id: its words are never released.
*Fix.* When the resolved table's address changes, cancel the job and drop the ahead map, before any
slice. `upload_ahead` skips a path already held, uploading nothing. One test for each.

With those two lines the mirror itself is safe when stale: thinking a path shared that is not (after the
cap retired it, a clear, or a switch of renderer) gives an ordinary miss; the reverse wastes lender time.
Say that a clear or a switch empties it, or every curve-free path is missed at the next crossing.

## Points

- **P1. Comparing by address** is safe only while something keeps the old table alive. The lender's
  pointer goes when the job is done, and a rebuilt table can then get the same address under the same job
  number. Say that the *results* hold the shared pointer until the frame has let go of them.
- **P2. "Retiring an ahead level falls on a cold crossing"** (section 5): also on a return to the kept
  level, which changes the level too. From level 4 with 2 kept, a nudge in makes 8; zooming out then
  returns to 2, a short frame today, and releases all of 8 in it: several ms [I]. Release by `drop_ahead`
  over the next frames, and let `wrong` time that return.
- **P3. "Until the embedder calls `drop_ahead`"**: say when the window calls it. If at rest, each drop and
  remake appends a level again, which is the old M5; if never, a third level is held while idle.
- **P4. The budget's base.** The last frame's time includes its own slice, and after a long crossing it is
  72 ms, so 7 ms are allowed next. Use the median of a few frames, less their slices.
- **P5. In the Summary**, say that 72.8 is the bench's jump between norms 4.26 and 1.065, not an edge a
  zoom crosses (now said only under "Predictions"), and that the table is for outward only.

## The questions asked

- **Always inside an approach?** Inward, yes, all the time; outward, half the time. *Work:* a continued
  zoom does the flattening it does today, earlier, plus paths never reached. Only turns waste it: 24 ms
  of one core and up to 20 ms of slices a level; with N2 fixed, once per half octave of travel. The design
  should say this of power in one line. *Steady frames:* 0.3 to 2.5 ms each while bytes are left, honestly
  stated. *Memory:* a third level is the normal state of a zooming window; Q2 says so.
- **Lasting memory:** the claim holds. 27.3 MB is inside 33.5, a second swing adds nothing, and a zoom
  through several edges appends levels in the order and number it does today, so its capacity is today's.
  The fourth level at a jump, 37.9 MB and 64 MiB, is right, as are 24.7 MB with design/027 and "at most
  one doubling" [C]. It rests on N1's answer: a second job must not append paths twice.
- **The table:** every share, slice and crossing figure follows from the appendix's rule and section 6's
  rows [C, recomputed]; the three "today" figures follow from design/027's. The basis is still one old
  profile, and the text says so.
- **The two that were declined.** *A check per path:* accepted. The whole table by address is coarser
  but safe with P1 and N3, and a rebuild costs today's frame. Its price should be named: a scene in which
  any one fill or anchor changes every frame never gains. *The tail moves back:* accepted. Keeping the
  level removes the case it was for, and it would need a new call in the renderer's interface.
