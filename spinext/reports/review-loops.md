# Review of loop skipping (D-150)

Reviewed: branch `spinext-loops` at `0e898b3e` against `spinext`, by `spinext/steps/r-loops.md`.
Reading only: nothing was built, timed or drawn. Marks: [R] read at the place cited; [C] worked by hand
or by a short script; [I] inferred. Paths are under `spinext/crates/`; `loops.rs`, `loops_tests.rs`,
`clip.rs`, `frame.rs` and `frame_oracle.rs` are in `spinext-timing/src/demo/`.

## Verdict

**The skipping is correct as far as reading can show. No must-fix.** Two should-fix items on the code
and its tests, and two small ones. None of them makes a wrong pixel. D-150's own condition for the merge
is separate and still open: a judged timing with Paris's deep zoom at least 0.8 ms faster and nothing
else slower. I found no such run recorded. S1 is a case where something is slower, and no timed scene
shows it.

## Must fix

None.

## Should fix

### S1. One small loop off G makes the clipper copy the whole path (`loops.rs` 100-119)

`near` borrows the path only when *no* loop is left out. As soon as one is, every kept command is copied
into a new `Path`, however little that saves.

Case: a coast of 1,048,576 points and one islet of 5 points, zoomed so that the coast's box meets G and
the islet is off it. Before: the clipper walks 1,048,581 commands. Now it walks 1,048,576, after copying
them. A command takes 56 bytes (`PathCommand`'s largest case is three points of two f64, plus the tag),
so that is 58.7 MB allocated, written and freed on every zoom frame [C]. With an islet between two large
loops the vector also grows by copying. Beside a walk of about 27 to 35 ms (26 to 33 ns a vertex,
`outline-chunks-count.md`) that is some milliseconds more [I, not timed], to save five commands.

The counted scenes do not show it: Paris keeps about 5% of its commands, Tiger has no such shape, and
the counted coast is a single loop, which gets no boxes at all.

Proposed: first add up the commands left out, and return the path itself unless they are a fair part of
it (say a quarter). Or give `clip_fill` the kept ranges and copy nothing, which also removes the copy on
Paris. The first form changes what `hand_paths_draw_the_same` expects of the commands walked.

### S2. No test draws a skipped loop on `simd` or `metal`

- Every test in `loops_tests.rs` draws with `CpuRenderer`. The one use of `Stage` is also on `cpu`.
- The strongest cross-renderer check, `frame_oracle.rs`, compares the live builder with a frozen one that
  clips the whole path, and asserts that `Built::segments` is **equal** (line 1012) and, on `metal`, that
  the frame, flush and pool logs are equal. A skipped loop lowers `segments`. So these tests can pass only
  while no loop is ever skipped in them, and they say nothing about this change.
- They stay that way by a narrow margin. I replayed the seeded mixes and the deep view on Tiger with a
  script, approximately [C]. At seed 101 (frames 5 to 21, 3,800 to 5,400 px a unit) and at the deep
  zoom's centre, clipped fills of several loops do have loops off G: paths 80 (97 commands) and 137 (152).
  Only `MIN_COMMANDS` = 256 keeps them out. Lowering it to 64 or 128, or another seed or scene, would make
  the oracle fail on a correct frame.

What is new for the GPU is a prepared fill with **no** segment, drawn by an instance or used as a group's
clip. Before, a loop off G still left border segments; now a shape whose box meets G but whose loops all
miss it gives an empty fill. Paris's deep zoom has such shapes: none of its 15 kept shapes has a segment
in G (`outline-chunks-count.md`). `metal` does take empty fills (`spinext-metal/tests/fill_bounds/mod.rs`
311, "empty alone"; buffers are at least 256 bytes, `batch.rs` 162-170), so I expect no fault [I].

Proposed: run `frames_are_the_same_with_and_without` on `simd` too, and on `metal` behind the usual
variable, with one more view in which every loop of a group's clip is off G. In `loops.rs`, beside
`MIN_COMMANDS`, say that `frame_oracle.rs` counts on Tiger's shapes staying below it. The oracle is a
frozen test file, so relaxing its line 1012 needs the owner.

### S3. "Byte for byte as before" has one exception, which should be written down

R21 allows 2^20 segments a fill. Before, each loop left of G put segments on G's border, so a shape with
enough loops there was refused and the frame failed with `TooManySegments`. Now those loops are gone and
the frame is drawn. Case: 600,000 small squares left of G on its rows, at least two border segments each
[C]. This is an improvement, but the module text (`loops.rs` 7-15) and the commit speak only of equal
pixels. One sentence there is enough. All other errors are the same, see question 2 below.

### S4. One test is looser than its text, and one branch has no test

- `misses` refuses to skip in two cases: a loop too far from its anchor, and one too far from O
  (`loops.rs` 138-139). `a_loop_out_of_range_is_still_refused` uses 1e15 with d = 0, which fails both
  parts, so dropping `(v + from_o)` is not caught. Case: a loop at x = 1.4e14 with d = 1e13. Whole: an
  error. With that part dropped: drawn.
- `only_the_loops_near_are_walked` works out the second view by hand but asserts only 32 to 48 segments.

## The brief's questions

**1. Loops left, above, below and right of G.** They are not kept in any form, and need not be [C].
Left, with G x from −32 to 96, O = (32, 24) and the square (−90, 0) to (−60, 40): the old clipper moves
all of it to x = −2048 subpixels and gives one segment down and one up between y = −768 and 512. Both have
the same x, so covers and areas cancel exactly in every row. Above and below, only horizontal segments are
left, which contribute nothing. Right, the pair lies on the column after G's last. So leaving the loop out
removes an exact zero, under both fill rules. The winding that a loop gives to pixels on its right is zero
once the loop is closed, and R20 closes every loop, with or without `Close`. A loop that surrounds G has a
box that meets G and is kept.

**2. Bounds.** All held [R, C].
- *Computed from* all end and control points, in path units about the anchor, unrounded. They do not
  depend on the view, so pan, zoom, rotation and shear reuse them. Each frame puts the four corners
  through the clipper's own expressions (shift, then `transform`). Each step is monotone in floating
  point, so no vertex can fall outside the corners' box.
- *Rounding* moves a vertex by at most half a subpixel; the margin is a whole pixel. A loop touching G, or
  exactly one pixel off it, is kept.
- *Under rotation* the test is on the box of a turned box: it may keep a loop needlessly, never the reverse.
- *NaN and infinities*: a point that is not finite means no boxes at all. An overflow in a corner, or a
  shift or L that is not finite, fails the range test and the loop is walked, so the clipper reports what
  it did before. (With overflow, either some corner is infinite or all are NaN; no mixture slips through.)
- *Empty loops, one-point loops, open subpaths*: each `MoveTo` starts a loop; R9 forbids a drawing command
  after `Close`. A path left with no commands is valid and gives an empty fill.
- *Edited path or reused id*: boxes are dropped whenever `Resolved::holds` finds any fill's `Arc`
  different, and the cache holds each `Arc`, so an address cannot be reused. After a failed frame
  `resolved` is empty, so the next frame drops the boxes too. `take_all` and a renderer switch drop them.

**3. Counters, damage, retained rasters, the remake decision.** None sees the skipped segments, except
`Built::segments` (`segments_prepared` in the timing tables, and the trace), which falls. The raster's key
holds the fill, L, the phase and d − O, not the content. Damage is the whole surface. Culling and the
"too large" test still use the whole shape. `shortened` counts kept segments only, and a skipped loop had
none. On `metal`, `candidates` and the pool's use may fall; pixels do not change.

**4. Cost where nothing is skipped.** Tiger, text, a full redraw and any frame that clips nothing: no
lookup and no memory, because the lookup is inside the preparing of a clipped fill that is missing. A
clipped fill under 256 commands or of one loop: one map lookup a preparation. A clipped fill with all loops
near: about 2.5 ns a loop (measured in `outline-chunks-count.md`) and no copy. First clip of a shape: two
passes over its commands. Memory: 36 bytes a loop, up to twice that because the vectors are not shrunk;
Paris at most about 1.2 MB, or 2.3 with the slack, kept until the scene changes. The exception is S1.

**5. Tests.** Good on geometry: hand-worked loops on all four sides, at and just past the margin, both
rules, six views, seeded curves, group clips, both preparations, clearing. Faults that none would catch:
- one that shows only on `simd` or `metal` (S2);
- the range test from O dropped (S4);
- the copy of S1, which is a cost and not a wrong result;
- a box that is much too large under rotation: outside the identity the tests only ask that *something*
  is left out, and the padding is 200 px away;
- on a machine without the scene file, anything only Paris shows: that test then prints a line and passes.

**6. Fit with other work.** No conflict found [R].
- *Per-tile (design/034) and rule I (design/023)*: a clipped fill reaches the renderer as prepared
  segments on either path, so fewer are listed. On a vertical edge at a pixel boundary rule I gives the
  same pair as today's rule, so question 1's argument holds there too. Loops left of G need no carry.
- *Straight lines kept once (design/027, 032)*: clipped fills are prepared by R19 and never enter the map
  of flattened paths, so the two do not meet.
- It stops being useful only if clipped shapes too are one day held on the GPU and transformed there.

## Notes

- The merge should be clean: `spinext` has no change under `spinext/crates/` since the branch left it.
- `loops_tests.rs` 839 is a comment line of 115 characters.

## Not checked

- Nothing was run. The progress log says `spinext-timing`'s 842 tests pass with the GPU; I did not see it.
- Whether Tiger's file was present for the oracle tests in that run. If it was, no Tiger shape of 256
  commands loses a loop in those views. My script cannot show that for stroke outlines, whose command
  counts come from the loader.
- Any time: the gain on Paris, and the size of the loss in S1.
- `metal` drawing Paris's deep zoom with loops skipped, against `cpu`.
