# pt8-t: tests for per-tile with two frames in flight (design/034 step t8)

You write the tests of step t8 before its builder starts (D-19). Tree `../spinext-pt8`,
branch `spinext-pt8`, cut from `spinext-pt5` (t4 and t5 work on the GPU).

**What t8 builds** (design/034 sections 5 and 8 and row t8; design/037's row t8 and item on
shared chunks; design/016 for frames in flight; design/028 for images from outside, their
bookkeeping only): a per-tile frame is no longer waited for; two may be on the GPU; the
buffers the CPU writes for a frame are not reused before it has run; releases while a frame
still reads; typing's copies.

**The witness**: `cpu` for every byte; the model's pool, with two frames in flight, for the
books.

**Tests**: (1) seeded sequences of rasters, releases and frames with frames held back by an
event, so that the CPU is really ahead: bytes, places (`per_tile_places`), books; (2) a
chunk whose last shape is released while a frame that draws it runs is not given out before
that frame has run, also when shapes of one chunk are released apart; (3) growth, a move of
slot words, an arena's compaction while a frame reads the old buffer; (4) every buffer the
CPU writes for a frame: a mutation for each that reuses it one frame early; (5) a failure of
the first of two frames, recovery, what is lost; (6) a third frame waits, and only then; (7)
timeline values, `ready_at`, waits counted; (8) typing: the copies the design names, and
that nothing else is copied; (9) the capacity rows with two frames in flight, against the
model, within the design's 0.02; (10) the timeline and release suites under per-tile.

Assumed names stand in one table at the top of one file. Tests that need the builder are
`#[ignore = "t8"]`; the tree compiles without it. A test asserts from its inputs that its
set holds the case it is for. Each test names the mutation it must catch. No existing or
protected test is edited: name each one the step makes false, and write its twin. None
allocates over 256 MiB.

**You may compile and run tests that need no GPU** only when no timing run is under way:
the directory `gpu.lock` in the scratchpad's root and a running `spinext-timing` say that
one is; if in doubt, write only. No GPU run.

Rules: `o1.md` "Rules"; "Kernel safety" of `g3.md`; `pt0k.md`'s last section. Commit
`wip t8-t: ...` on your branch, by path. First settle from the designs exactly what the step
covers, and say it at the top of your hand-back; then files, cases, what is unclear (with
the reading you took), the commands in order, the likeliest faults.
