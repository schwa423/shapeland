# pt7-t: tests for per-tile's images (design/034 step t7)

You write the tests of step t7 before its builder starts (D-19). Tree `../spinext-pt7`,
branch `spinext-pt7`, cut from `spinext-pt5` (t4 and t5 work on the GPU).

**What t7 builds** (design/034 sections 5 and 8 and row t7; design/024, design/022): image
fills in per-tile's blend, from one shared source of colour functions with the sort-based
composite, whose compiled code must stay as it is; a frame drawn into an image; effects
(shadows, blur, frosted glass) on that path. Gradients are on another branch
(`spinext-paint-core`): not in t7.

**The witness**: `cpu` for every byte.

**Tests**: (1) the image and effect suites under per-tile: their commands, and twins where a
test reads the sort-based path's own numbers; (2) images under clips, groups, opacity, on
tile edges, partly outside, scaled, an empty source rectangle, opaque marks and what they
hide (a solid tile of an opaque image ends the walk down, one not marked does not); (3) an
image changed or released between frames; a frame into an image that the next frame reads;
(4) effects over per-tile's lists, whose tables are sized for the target; (5) composite's
compiled code and source hash unchanged; (6) dispatches the same whatever the scene holds;
(7) refusals that end with t7, and those that stay.

Assumed names stand in one table at the top of one file. Tests that need the builder are
`#[ignore = "t7"]`; the tree compiles without it. A test asserts from its inputs that its
set holds the case it is for. Each test names the mutation it must catch. No existing or
protected test is edited: name each one the step makes false, and write its twin. None
allocates over 256 MiB.

**You may compile and run tests that need no GPU** only when no timing run is under way:
the directory `gpu.lock` in the scratchpad's root and a running `spinext-timing` say that
one is; if in doubt, write only. No GPU run.

Rules: `o1.md` "Rules"; "Kernel safety" of `g3.md`; `pt0k.md`'s last section. Commit
`wip t7-t: ...` on your branch, by path. First settle from the designs exactly what the step
covers, and say it at the top of your hand-back; then files, cases, what is unclear (with
the reading you took), the commands in order, the likeliest faults.
