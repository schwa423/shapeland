# Spinext test cycle: where the time goes (2026-12-21)

Measured on branch `spinext` with other agents building (load average 2 to 25),
so seconds are rough; ratios and causes are the point. Sources: the last full
check log (`merge018/check/{test,gpu}.log`, 10:21 to 10:37 today) and this
run's logs in this directory (`gpu-*.log`, `render-cases.txt`, `child.log`,
`par.log`, `pertest.txt`, `build-*.log`).

Note on the "4 min non-GPU" figure: it comes from the old `run.sh`, which ran
the GPU crates' tests twice (once without Metal). Under today's `check.sh full`
the non-GPU step runs only core/cpu/simd/sort/testkit (+ shapeland crates):
about 57 s of test binaries (555 tests) plus the build. The CPU-only binaries
of the GPU crates (model_*, sp1_model, layer_model ...) run in the locked GPU
step: 86 s there, serially.

## 1. Test files over 5 s (one run each, seconds)

| file (crate) | s | tests | kind |
|---|---:|---:|---|
| gpu_render (metal) | 249 (check) / 296 (here) | 97 | GPU harness |
| gpu_compare (timing) | 116 / 117 | 1 | timing harness, 90 s sleep |
| gpu_sp1 (metal) | 57 / 72 | 10 | GPU harness |
| model_items (metal) | 32 / 32 | 3 | CPU, under GPU lock |
| gpu_lifetime (metal) | 30 / 33 | 3 | GPU harness |
| gpu_run (timing) | 24 / 24 | 6 | timing harness |
| counters_clips_brute (cpu) | 23 / 22 | 1 | CPU |
| gpu_flat (metal) | 20 / 24 | 6 | GPU harness |
| gpu_crossing_kinds (timing) | 19 / 19 | 2 | timing harness |
| gpu_solid (metal) | 12 | 10 | GPU harness |
| gpu_rasterize_all (metal) | 12 | 17 | GPU harness |
| sp1_model (metal) | 11 / 11 | 7 | CPU, under GPU lock |
| model_counts (metal) | 7 / 7 | 3 | CPU, under GPU lock |
| gpu_frame_cost (metal) | 7 | 15 | GPU harness |
| gpu_packed (metal) | 7 | 13 | GPU harness |
| gpu_flat_scenes (timing) | 7 | 10 | GPU harness |
| gpu_xform (metal) | 6.5 | 7 | GPU harness |
| faulty (sort) | 6 / 6 | 15 | Metal sorter, ~2.4 s fixed per test |
| gpu_flat_renderer (metal) | 5 | 21 | GPU harness |

GPU step total 681 s: 435 s in the 28 files that use `harness::run_in_child`,
160 s in the three timing-harness files, 86 s in CPU-only binaries.

## 2. Causes

**C1. GPU cases are latency-bound and run strictly one at a time.**
`tests/harness/mod.rs:29` holds a process-wide `GPU` Mutex around every child
(`run_case`, :161), and each child calls rasterize/render, each of which
waits for its command buffer. CPU use in the child is small: `/usr/bin/time`
on `all/conformance_all` (full validation) real 10.5 s, user 2.7, sys 2.0;
`repeat/twenty` real 13.8, user 4.4, sys 5.7 (`child.log`). Both the CPU and
the GPU are mostly idle. Running children concurrently (`par.log`, full
validation, all passed): the four selections' `conformance_all` 43.0 s serial
vs 14.8 s four at once (2.9x); four `multiapp_rounded` 7.8 vs 2.7 s (2.9x);
`repeat/twenty` + `all/conformance_all` 23.2 vs 14.1 s two at once (1.65x).
Renderer construction is not a per-test fixed cost worth caching: the
smallest cases (`stage/*`, `place/conformance_03`) take 0.1 s in the child,
process spawn and kernel compile included.

**C2. `gpu_render`'s repeated runs are 40% of the file.** `repeat/two_hundred`
88 s, `repeat/twenty` 15 + 13.5 s, `repeat/once` 0.8 + 0.8 s
(`render-cases.txt`). The test `two_hundred_under_api_validation_in_release`
(`gpu_render.rs:418`) runs `repeat/once` and `repeat/twenty` again before the
200 runs, so the once/twenty cases run twice per check. The 200 runs are 2,800
plays, each on a new renderer (`gpu_render.rs:1349`); about 31 ms per play, of
which an estimated half is renderer construction (no-validation run: 25 ms per
play of ~60 calls at ~0.2 ms per call from conformance_all).

**C3. Shader validation doubles or triples a case.** Full / API-only / none
(`child.log`): repeat/twenty 13.8 / 9.6 / 6.9 s; all/conformance_all 10.5 /
4.4 / 3.3; capacity/all/generated 5.6 / 3.5 / 3.1; all/values_multiapp 1.6 /
0.8 / 0.65.

**C4. `gpu_compare` sleeps 90 s.** `spinext-timing/src/compare.rs:83` `PAUSE`
= 90 s unless the 1-minute load average is under 2 (`:85`, `:1623`); during a
check it never is (load 20+ today). The test (`tests/gpu_compare.rs:121`) has
no way to skip it. 90 of its 116 s.

**C5. Conformance work is repeated across tests in `gpu_render`.** Per
selection, checks 2 to 14 run as separate tests and again through `run_all`
(`gpu_render.rs:181-268`, `whole` :697): 54 s of per-check tests plus 32 s of
`run_all` over the four selections. The bring-up selections composite, sort
and place (design/006) cost 86 s, plus `capacity/place/*` 21 s; `all` is
51 s. In each `*equal_cpu` case the CPU reference play is recomputed per
selection (`common/mod.rs:183`), but CPU time is small (C1), so caching it
would not pay.

**C6. Two CPU tests are one long single-threaded loop.**
`model_items.rs:434` `items_of_long_segments_equal_the_segments_pieces`
31.2 s of the file's 31.8 (7,000+ segments up to R7's limit, each checked at
B = 1, 3, ITEM_CELLS); it runs inside the locked GPU step.
`counters_clips_brute.rs:334` 22.3 s, one test, a loop over seeds. Both are
independent per case, so threads would cut them about 5x on 8 P-cores.
Also `sp1_model::today_order_gives_the_same_fields_records_counts_and_pixels`
10.4 s and `model_counts::generated_counts_equal_cpu` 6.7 s.

**C7. The build is not the long pole.** `cargo test --release --no-run
--workspace` after `touch`: spinext-core/src/lib.rs 46 s (under load 25; the
check log shows 45 s), spinext-metal/src/renderer.rs 31 s, one test file
(gpu_render.rs) 2 s, the shared `tests/stage_check/mod.rs` (compiled into 20
binaries) 7 s. 151 test executables. The critical path is the
`spinext_timing` lib's unit-test target (22 to 35 s; 32k lines, 143 unit
tests), not linking: test-binary units sum to 333 CPU-s over 10 cores, about
equal to the critical path. Build is about 5% of the full tier. (Not measured:
`incremental = true` for release, which would need a cold rebuild.)

## 3. Ranked candidate changes

Savings: full tier first; "fast" means `check.sh fast spinext-metal` (or
spinext-timing), which runs those crates' whole GPU suites.

1. **Run up to N=4 harness children at once** (harness/mod.rs: the `GPU`
   Mutex becomes a counting semaphore, N from an env var, default 4; files
   that time things or test the harness's own timeouts, e.g. `gpu.rs`, keep
   N=1; run the GPU step with libtest's default threads, as now). Kind: test
   support code. Saves ~200 to 250 s full and in fast metal (435 s of harness
   files at ~2.9x, less where a file has one long case: gpu_render is bounded
   by repeat/two_hundred 88 s, gpu_sp1 by sort_frame_corpus 23 s).
   **No coverage given up.** Risks: timeouts were set for serial runs (they
   have wide margins), GPU sharing with other agents' jobs.
2. **A `--pause-s` (or `--no-pause`) option for `compare`, passed as 0 by
   gpu_compare.rs.** Kind: a CLI option plus one argument in the test's
   command line, no assertion changed. Saves 90 s full and in fast timing.
   **No coverage given up** (the pause is not asserted; the load rule can
   keep a unit test).
3. **`repeat/two_hundred`: drop the second once/twenty from
   `two_hundred_under_api_validation_in_release`** (15 s, **no coverage given
   up**: the sibling tests run exactly those cases) **and/or move the 200 runs
   to a soak tier** (`#[ignore]` run via `IGNORED` before a merge, or the full
   tier only). Kind: edits an existing test (owner approval). Saves 15 s, or
   ~100 s full/fast without #1 and ~30 to 90 s with #1 (it is then the long
   pole). The second gives up per-commit 200-run soak coverage.
4. **Thread the two long CPU loops** (model_items long segments,
   counters_clips_brute; the latter's damage list drawn first, in order, so
   the cases are identical). Kind: test body restructured, same cases and
   assertions (owner to confirm it counts as unchanged). Saves ~25 s in the
   locked GPU step and ~18 s in the non-GPU step. **No coverage given up.**
5. **Move the GPU crates' CPU-only binaries out of the lock and overlap the
   two steps** (check.sh: the non-GPU step also runs `--test model_items
   --test sp1_model ...` of the GPU crates without Metal; the GPU step lists
   only the `gpu*` files; the non-GPU step runs concurrently with the locked
   step, timing files excepted). Kind: how tests are run. Saves up to ~2.5
   min wall full (86 s moved, plus the non-GPU step's ~60 to 100 s
   overlapped); none in fast. **No coverage given up**; risk: CPU load during
   GPU timing assertions (gpu_compare's 1.1 to 1.5 ratio).
6. **Trim gpu_render's repeated conformance work** (keep either per-check
   tests or `run_all` per selection; run the bring-up selections composite,
   sort, place in the full tier only). Kind: edits test cases and protected
   conformance checks (owner, per case). Saves 32 to 54 s, plus up to 107 s
   from the selections, in fast; about a third of that after #1. Gives up
   coverage of the dropped combinations.
7. **Shader validation in the full tier only** (fast tier API-only, via the
   harness's `Validation`). Kind: how tests are run. Saves ~40 to 60% of
   harness time in fast (~150 to 250 s before #1). Gives up out-of-bounds
   detection between full checks.
8. **Build: leave it.** Fewer test binaries or a cheaper test profile would
   save at most 10 to 20 s per spinext-core change. Revisit if the
   spinext-timing unit-test target keeps growing (critical path 22 to 35 s).

Not determined: the split of a play's time between renderer construction and
calls (estimated from rates, not measured); exact speedup of #1 across whole
files (measured on cases, not with the harness changed); the effect of
`incremental = true`; whether gpu.rs's self-tests of the harness tolerate
concurrency.

## 4. Outcome (2026-12-21)

Changes 1, 3 (the repeated once and twenty only) and 4 are in, and of
change 2 the tool's `--pause-s` option (D-97). `gpu_compare.rs` still
runs with the default pause: its busy-loop case (2 runs a side) fails
when something compiles beside it, pause or none, and every check that
had the pause passed under load while the one check without it failed.
Test seconds of the full tier, summed from the logs' `finished in`
lines, the merged tree against the same day's full tier before: GPU
crates 677 to 441, spinext-timing with `baselines` 195 to 192, the
other crates 66 to 40; 938 to 673 in all. Totals 865, 1,029 and 451
passed, 0 failed (one unit test added).

`check.sh`, fast tier only: the 200-repeat soak is skipped
(`gpu_render` 46 s where the full tier takes about 112), and with
`FEATURES` set spinext-timing's tests run with the features only,
`TESTS` narrowing that run too. The full tier is unchanged. Change 5's
overlap of the non-GPU step with the locked step is not made: CPU load
beside `gpu_compare` is what fails it.
