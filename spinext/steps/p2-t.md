# p2-t: tests of design/029's step p2 by a second agent

Tree: worktree `spinext-paint-core`, branch of the same name, HEAD
`34c4581a`. Read `spinext/steps/p2.md` there, design/029 sections 2 to 5,
rules R51 and R52 and R7 in that tree's `spinext/SPEC.md`, then the code of
p2 (`map.rs` in `spinext-core`, `conformance/maps.rs` in the testkit).

**Part 1, now: write only.** A timing run is about to start or going on: no
cargo, no build, no GPU until the main session says so. Write the tests
from the text of the rules and the design, not from the code:
- R7's order and every limit, at, just inside and just past it;
- `place_map` against exact rationals written apart from the code: limits,
  nearly singular transforms, positions far away, a scale animated through
  zero, all three spaces. Ruling: an offset (C, F) past its limit is held
  at the limit, so pixels on the surface read the correct edge; the other
  numbers past a limit give the constant map;
- `map_of`, `paint_cut`, `pixels_reading`;
- the refusal at every render call of every renderer, with the target
  unchanged, and a frame without maps equal to before;
- `moved_frame` in `spinext-effects` with maps;
- check 16 against wrong renderers of your own (at least six kinds not
  among the builder's twelve).
New files only (`tests/maps_*.rs`); no edit of an existing test, golden,
fixture or conformance check. List the mutations each test must catch.

**Part 2, when told:** compile, run, try the mutations (restore with `cp`,
`touch`, `cmp`), fast tier under the GPU lock.

Rules: "Rules" of `spinext/steps/o1.md`; no commit but `wip` ones on the
branch, by path; a fault in the code is reported, not fixed.
