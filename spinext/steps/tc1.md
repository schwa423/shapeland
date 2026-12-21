# tc1: four test-cycle changes (D-97)

Branch `spinext-tc` off `spinext`. Read D-97 in `plan/decisions.md`
and `spinext/reports/test-cycle.md` (changes 1, 2, 3 and 4 and the
measurements behind them). One builder; no assertion of any test
changes; the same cases run; the set of test names is unchanged
except where 3a removes a duplicated run inside one test.

1. **Up to four GPU child cases at once.** `spinext-metal/tests/harness/mod.rs`
   serializes children behind a global mutex (about line 29). Replace
   it with a counting gate of four (std only; no new crate), keeping
   the per-child watchdog and every environment variable as they are.
   Check every user of the harness for a dependence on one-at-a-time
   (shared temporary paths, device-wide state, tests that measure
   time, the tests of the harness itself in `tests/gpu.rs`): where a
   test needs to be alone, give the harness an exclusive mode for it
   and say which tests use it and why. A failing child must still fail
   its own test and no other.
2. **`compare --pause-s N`.** `spinext-timing/src/compare.rs` sleeps 90 s
   when the load average is 2 or more (about line 83). Add the option
   (seconds, default 90, 0 disables; documented in the module comment
   and the usage text; parsed like the other options, with a unit test
   in the source file's own tests if it has them) and pass `--pause-s 0`
   from `spinext-timing/tests/gpu_compare.rs`. Nothing else in that test
   changes.
3. **(3a) `repeat/two_hundred`** in `spinext-metal/tests/gpu_render.rs`:
   it runs the once and twenty cases a second time; remove that second
   run only. The 200 repeats and every assertion stay.
4. **Two long loops on threads.** The long-segments loop of
   `spinext-metal/tests/model_items.rs` and the brute-force loop named
   `counters_clips_brute` (find it; if it lives in
   `spinext-cpu/tests/counters.rs`, that protected file may be edited
   for exactly this, D-97): split the same cases over
   `std::thread::scope` threads (at most the machine's parallelism),
   every case still asserted, a failure still reported with its case.

For each change, show it does what it should: before and after seconds
of the affected test files (same machine state, from the test runner's
"finished in" lines), the before and after count of passed tests per
file (equal, except none), and for change 1 a deliberately failing
case (a temporary one, removed again) failing alone while its
neighbours pass. Do not touch `check.sh`.

## Must pass

`spinext/scripts/check.sh fast OUT spinext-cpu spinext-metal spinext-timing`
with `GPU_LOCK`, `SPINEXT_CORPUS`, `SPINEXT_BENCH_SCENES` as the prompt
gives: every stage 0, totals equal to the same command run before your
changes (run it first and keep its logs).

## Report

Per change: files, what was done, seconds before and after, anything
that needed the exclusive mode, anything not done and why.
