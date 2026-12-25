# pt9: per-tile in the demo and the timing harness, Q5's first fix (design/034 step t9) - builder

Tree `../spinext-pt9`, branch `spinext-pt9`: t2 to t8 joined, then t9's tests by another
agent (575b5729, 8c730926; brief `pt9-t.md`). The join of t7 into t8 is having its last GPU
runs in `../spinext-pt8`; fixes from there are merged in later, so keep changes in
`spinext-metal` small and list the functions touched.

**Build** what `pt9-t.md` lists: the setting `--path sort-based|per-tile` in the demo, `run`,
`app` and `compare`; per-tile's CPU slices and stage samples; Q5 (i); the steady pan's row;
the commands of `tests/per_tile_suites_t9.rs`; `TRACE.md`'s GPU table; the row names in the
timing tool's own `compare.rs` (`ROW_CLOCKS`; not the testkit's). Not Q5 (ii).

**Rulings** (the test author's readings are accepted):
- A shape made whole stays whole when a later guard crosses it, on both paths.
- With no option given the harness passes nothing, so that the feature `per-tile-default`
  still reaches the timing suites; a test or a printed line shows which path ran.
- The meadow's capacity (1.26 to 1.48 against 1.25) goes to the owner: the test stays
  ignored with its reason. Do not change the pool for it.
- `trace_md_lists_the_gpu_slices` becomes false: mend it to the new table, the smallest edit,
  no check loosened, and name it. The paired clock is being taken out on another branch
  (`spinext-unclk`): use nothing of it.

**Tests**: mend names in the one table, remove `#[ignore = "t9"]`, change no assertion; a
test you think wrong is reported with evidence. Run the author's commands in their order.

**GPU**: only with `SPINEXT_REQUIRE_METAL=1`, one command at a time, short turns, under the
lock directory `/private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock` (`until mkdir`,
`rmdir` after, also on failure); another builder uses it too. A case that times out twice
stops the work. While a timing run is under way (`pgrep -f timing-bin/`) build nothing.
Never open the demo or a window: the setting in the demo is tested by its parser.

Rules: `o1.md` "Rules"; "Kernel safety" of `g3.md`; `pt0k.md`'s last section; say why at each
questionable choice (D-164); `CARGO_BUILD_JOBS=3`; `SPINEXT_CORPUS` and
`SPINEXT_BENCH_SCENES` as in `o1.md`'s side trees. No timing for judgement. Commit
`wip t9: ...` by path. Hand back once: what is built, departures, tests mended and why,
results as counts, worries, functions touched in `spinext-metal`.
