# sort-6: look-back with Decoupled Fallback (second version, step 2)

design/004 "Second version", second step. Read
`spinext/steps/sort-rules.md` (binding), `design/004-spinext-sort.md`
whole (the look-back paragraph, its four required tests and the
statement of what the evidence is), `spinext/reports/sort.md` (the
section on the ranking scatter above all), and in
`research/radix-sort-survey.md` the sections on Onesweep, decoupled
look-back and Decoupled Fallback, plus what
`research/radix-sort-fuchsia.md` says about look-back. The clean-room
bar stands: you read no sort or scan implementation, anywhere, and not
the paper's artifact. If the notes do not give you enough to build
this safely, stop and say exactly what is missing; a researcher
extends the notes.

## Why

sort-5's table at 2²⁴ keys: with the ranking scatter, the count and
scan stages are 46% to 73% of the three stages (count alone 44% to
69%), and the whole sort moves bytes at 0.115 to 0.203 of the copy
bound. The count stage reads every key once per pass. Look-back
removes that read and the scan dispatch from each pass. Josh asked to
see what difference it makes, measured.

## What to build

1. **A third path, selectable, beside the two that exist.** Both stay
   in the crate unchanged and the default stays what it is.
2. **One histogram read before the first pass:** every pass's 256
   digit totals for the whole input, from one read of the keys, and
   from them each pass's global digit offsets.
3. **Each pass is one scatter dispatch.** A threadgroup owns a block.
   It ranks its keys as sort-5's kernel does, which also gives its 256
   digit counts. It posts them, obtains for each digit the total over
   all earlier blocks by reading what those blocks have posted, and
   writes each key to global offset + earlier blocks' total + rank.
   Posted state is 32-bit words; only 32-bit atomic operations that
   this GPU family has; no 64-bit atomics.
4. **The fallback, which is the point of the step.** A block that
   finds an earlier block not yet posted re-reads a fixed number of
   times (a constant, settable per sorter for the tests below). After
   that it counts that block's digits itself from the pass's input,
   which does not change during the pass, and posts the result on
   that block's behalf. Requirements, each to be argued in the README
   before the kernel is written:
   - every loop has a bound fixed before it starts, and no thread
     ever waits on another threadgroup being scheduled;
   - a post made by a fallback and the block's own post carry the
     same values, so it does not matter which lands, or in what order;
   - a reader never uses a half-written post (say how a post of 256
     words is made visible as one unit, or why readers need not care);
   - the result is the stable sort the suite checks, whatever the
     interleaving.
5. **Counters:** fallbacks started and fallbacks completed, as atomic
   counters the sorter returns with each sort. Also count how many
   blocks found their own entry already posted by a fallback when they
   came to post. Josh asked whether such a block can exit early, or
   skip part of its work: say whether anything can be skipped in your
   scheme, what it would save, and build it only if it is simple and
   leaves the arguments in item 4 intact.
6. **Both forms** (count known on the CPU, count read on the GPU), as
   the other paths have.
7. **A CPU model** in `src/model.rs` of what a block computes,
   including the fallback's count of another block, and kernel tests
   against it.
8. **The suite, unchanged, passes for the new path** in both forms at
   blocks of 256 and 1024 (and a small block if your scheme allows
   one).
9. **design/004's four required tests,** each in a child process under
   the timeout and each compared with the reference sort byte for
   byte:
   - forced fallback: the re-read limit at zero;
   - withheld posts: a test-only switch that stops chosen blocks from
     posting (every k-th, a seeded random set, and the first), so their
     successors must fall back; the counters must show it;
   - delayed blocks: a test-only bounded busy loop before chosen
     blocks post, so fallbacks race with the real post;
   - many repetitions at 2²⁰ to 2²⁴ keys with the counters reported.
   The test-only switches are compiled into the kernel only for the
   tests (a separate compile option or kernel variant), so the
   measured kernel does not carry them; say how.
10. **Measurements:** one run of `examples/measure.rs` with all three
    paths side by side at the same sizes, keys and `lo`: whole-sort
    time, the fractions of the bounds as now, per-stage times from the
    GPU timestamps (the histogram read, and each pass's scatter), the
    three counters per configuration, and bytes moved per key as you
    account them. Old data files must still render. Timing needs no
    idle machine at large sizes; say what else was running and give
    the spreads. Do not edit `spinext/reports/sort.md`; leave the data
    file in the scratchpad directory you were given and say where.

## Safety rules for GPU work

Every GPU test runs in a child process with a timeout, with API and
shader validation on. Make a `wip sort-6:` commit before the first run
of each new kernel and before the first run with atomics. If a test
times out twice on the same kernel, stop and report: do not raise the
timeout, and do not "fix" a lock-up by adding waiting. No size may use
more than a quarter of the device's recommended working set. If the
machine's display or other apps misbehave during a run, stop and
report.

## May change

`spinext/crates/spinext-sort/src/**` (not `suite.rs`),
`spinext/crates/spinext-sort/tests/metal.rs` and new test files,
`spinext/crates/spinext-sort/examples/measure.rs`,
`spinext/crates/spinext-sort/README.md`, `Cargo.toml` features of the
crates design/004 names. Not the protected test files, not `suite.rs`,
not the reports.

## Must pass

- `cargo fmt --all --check`
- `cargo clippy -p spinext-sort --all-targets -- -D warnings`
- `SPINEXT_REQUIRE_METAL=1 cargo test -p spinext-sort --release`
- `SPINEXT_REQUIRE_METAL=1 cargo test -p spinext-sort`
- the measurement program runs to the end for all three paths
- for each new test, a mutation of the kernel or model that fails it,
  restored byte for byte; among them: a fallback that posts a wrong
  count, a reader that uses a post before it is complete, and a
  re-read limit that is ignored

Reply with: the scheme and the four arguments of item 4; which atomic
operations you used and how you established they exist and behave;
files changed; tests and their mutations; every `unsafe` block added;
the three-path table at 2²⁴ with stage times and the counters; what
the counters showed in ordinary runs (how often a fallback happens
when nothing is withheld); your answer on the early exit; anything you
stopped on, any timeout, and anything you could not verify. Report
findings only; do not recommend what to build next.
