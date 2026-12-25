# pt9-t: tests for per-tile's harness side and Q5's first fix (design/034 step t9)

You write the tests of step t9 before its builder starts (D-19). Tree `../spinext-pt9`,
branch `spinext-pt9`, cut from `spinext-pt7` (t2 to t5 and t7 work on the GPU). t6 and t8
work on their own branches and are being joined; they come in before the builder starts, so
write against their public names as those branches have them (`git --no-pager show
--no-ext-diff spinext-pt8:PATH`), and do not edit files that they changed.

**What t9 builds** (design/034 row t9, section 8 with its four numbered points and "To
decide before the run", Q5 (a); design/037's row "t9, t10, c1"; design/021 for markers):
the setting that picks the path in the demo, the retention layer and the timing harness;
per-tile's trace markers and stage samples; Q5's first fix (i), the prepared segments of
shapes on the guard's edge kept; the row of a steady pan with its worst frame and total;
capacities of the added rows (images, effects, text, typing, first frames), computed before
any run. Fix (ii) is not built now: say from the design what the steady pan's row must show
so that the owner can decide it.

**The witness**: `cpu` for every byte; the model's pool for capacities; counts for work.

**Tests**: (1) the bench views, demo scenes (meadow, cards, tiger, text) under both paths
equal `cpu`, 0 pixels apart; (2) the setting: default unchanged, the same words give the
same path in demo, timing and retention, a wrong word is an error; no `per-tile` feature
needed to run the default; (3) Q5 (i): a pan that leaves the guard prepares only what is
new (counted segments), the kept memory is bounded and given back, bytes equal a renderer
that kept nothing; seeded pans there and back, zooms between; (4) the retention layer never
holds a raster of the wrong path, and its counts under per-tile; (5) markers: a slice a
stage, nested as design/021 says, none missing with images, bands, long lists; stage samples
sum to the command buffer within the rule in use; (6) the steady pan's row and the added
rows: names, units, and that a comparison refuses two runs of unlike settings; (7) computed
capacities, both frames waited for and in flight, each against design/034's 1.25 and
design/037's 1.33 and 1.55: a row over its limit is a finding, not a test to loosen.

Assumed names stand in one table at the top of one file. Tests that need the builder are
`#[ignore = "t9"]`; the tree compiles without it. A test asserts from its inputs that its
set holds the case it is for. Each test names the mutation it must catch. No existing or
protected test is edited: name each one the step makes false, and write its twin.

**You may compile and run tests that need no GPU** (`CARGO_BUILD_JOBS=2`), except while a
timing run is under way (`pgrep -f timing-bin/`). No GPU run. Never open the demo or a window.

Rules: `o1.md` "Rules"; "Kernel safety" of `g3.md`; `pt0k.md`'s last section; say why at
each questionable choice (D-164). Commit `wip t9-t: ...` on your branch, by path. First
settle from the designs exactly what the step covers, and say it at the top of your
hand-back; then files, cases, what is unclear (with the reading you took), protected files
the step would touch, the commands in order, the likeliest faults.
