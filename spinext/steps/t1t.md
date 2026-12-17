# t1t: tests of the timing harness's skeleton (design/009, step t1)

You are a test agent: you write tests from the design and from the
documented contracts of the public functions, not from their bodies,
and you change no production code except for mutations, which you
restore. Read `spinext/steps/README.md` first; it is binding, and
where it differs from this brief the brief wins. Then read
`design/009-spinext-timing-harness.md` in full ("Measurement method",
"Machine state", "The thread profile" and "Testing plan" are the
requirements) and the doc comments of
`spinext/crates/spinext-timing/src/{stats,tsv,state,profile}.rs`.

No GPU work: nothing here touches Metal, and you take no GPU lock.
You commit nothing.

A test that fails on the code as it is, is a finding: report it first
in your reply, keep the test as written (marked `#[ignore]` with the
reason only if it would otherwise block the Must pass list), and do
not bend the expectation to the code. A doc comment that does not
say enough to derive an expectation is also a finding: name the
function and what is missing, and test what the design says.

## Build

Integration tests under `spinext/crates/spinext-timing/tests/`, one
file per module. Expected values are computed by hand or by an
independent few lines in the test (state the derivation in a
comment); they are never produced by the function under test.

1. **`stats.rs`**, every host, all on synthetic data made by a small
   seeded generator of the test's own (not the crate's):
   - median, quartiles and the upper-median convention on lists of
     odd and even length, of one element and with ties, against
     hand-computed values; the median of run medians and the pooled
     median on a set where the two differ;
   - slow detection: a row slow above 1.25 times the reference and
     not at it (values just below, at and just above the threshold);
     the scene rule at 1.4 on the chain's sum; the reference taken
     from the set summarized; a synthetic mixture with a known share
     of runs at 2 times recovered within 5 points;
   - the bootstrap interval of the ratio of medians: covers a known
     ratio in at least 93 of 100 seeded trials at 95%; the same seed
     gives the same interval; the interval of a set against itself
     contains 1;
   - "established": A/A synthetic sets established in at most 5 of
     100 seeded trials; a 5% shift established in at least 90 of 100
     at 16 runs per side (state the noise model and its spread: run
     medians with a relative standard deviation of 1.5%, and if the
     90 cannot be met at that spread say so as a finding rather than
     shrinking the noise); fewer than 16 runs per build never
     established; a ratio inside 0.98 to 1.02 never established
     whatever the interval;
   - Fisher's exact test, one-sided, against tabulated values: 3 of
     36 against 9 of 36 (p about 0.056, the comparison in
     `spinext/reports/data/s4f2-reference/README.md`; compute it
     yourself from the hypergeometric sum), a table with
     a zero cell, a balanced table (p at least 0.5), and one
     hand-computed small table with the hypergeometric sum written
     out in the comment.
2. **`tsv.rs`**, every host: each of the three files round-trips
   (write, read, equal), including the `#` header parameters, an
   empty table, a field holding "unavailable" with a reason, and
   values at the extremes of their types; a line with a missing or
   an extra field is refused with an error that names the line; the
   reader accepts what the writer wrote byte for byte when written
   twice (the output is deterministic).
3. **`state.rs`**, macOS (on other hosts one test: every item reads
   "unavailable"): every per-run item of the design's table is
   either a value of the documented form or "unavailable" with a
   non-empty reason; reading twice in a row gives the same value for
   the items that cannot change in between (model, OS build, core
   counts, display mode when one is present). Do not assert a value
   that depends on how the machine is set up today (power source,
   low-power mode, thermal state): assert the form.
4. **`profile.rs`**, macOS: each part applied on a thread of the
   test's own and read back as set, and the default read back on a
   thread that set nothing: QoS class; the time-constraint policy
   with the period given (read back period, computation and
   constraint as the docs say they are derived); joining and leaving
   the workgroup interval; the process activity begun and ended.
   The CPU number of the calling thread is below the logical CPU
   count; the core map has one entry per logical CPU and its counts
   of P and E CPUs equal `sysctl -n hw.perflevel0.logicalcpu` and
   `hw.perflevel1.logicalcpu` (run `sysctl` as a child process from
   the test); the P-core CPU time is at most the process's total CPU
   time and does not decrease across a bounded busy loop.
   **A thread under the time-constraint policy runs a fixed loop of
   under 100 ms and then leaves the policy or exits: no test spins
   without bound, and no test raises the policy on the test
   harness's own thread.** A part that the builder reported as
   unavailable on this machine is tested for reporting so, not for
   applying.
5. **The binary**: `spinext-timing state` and `spinext-timing profile`
   run as child processes (`env!("CARGO_BIN_EXE_spinext-timing")`)
   exit 0 and print one line per item the docs name; an unknown
   subcommand exits non-zero with a usage line.

## Mutations

For each of these, change the production code, run the test that
should fail, read the failure, restore the file (`cmp` against a
copy, then `touch`), and record the mutation and the failing
assertion in the test's doc comment ("Mutation checked: ..."):
the lower median in place of the upper; the first quartile's index
off by one; the slow threshold compared with `>=`; the scene rule
using the row threshold; the bootstrap resampling samples in place
of runs (or, if the function only ever sees run medians, resampling
without replacement); "established" dropping the 16-run minimum;
"established" dropping the 0.98 to 1.02 band; Fisher's test
two-sided; the TSV reader accepting a short line; the core map
counting every CPU as P. A mutation that is not caught is recorded
as "Not caught" with the reason, not hidden.

## May change

New files under `spinext/crates/spinext-timing/tests/`; the crate's
`Cargo.toml` for dev-dependencies already in `Cargo.lock` only (name
any you add). Production files only for a mutation, restored. Nothing
else.

## Must pass

From the worktree root, each read to its end:

- `cargo fmt --check -p spinext-timing`;
- `cargo clippy --offline --workspace --all-targets -- -D warnings`;
- `cargo clippy --offline --target aarch64-linux-android -p spinext-timing --all-targets -- -D warnings`;
- `cargo test --offline --release -p spinext-timing`, run three times
  (the seeded tests must give the same result each time; the profile
  and state tests must not flake), each under 60 s;
- `git --no-pager diff --no-ext-diff --stat` shows no production file.

## Reply

At most 350 words: findings first (failing tests, docs that could not
be tested from, flakes seen); the tests by module with their counts;
every mutation with caught or not caught; the three test runs' times;
the Must pass results; lines starting `Friction:`.
