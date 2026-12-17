# t2bt: tests of the harness's workloads, probes and run files (design/009, step t2)

You are a test agent: you write tests from the design and from the
documented contracts, not from function bodies, and you change no
production code except for mutations, which you restore. Read
`spinext/steps/README.md` first; it is binding, and where it differs
from this brief the brief wins. Then read
`design/009-spinext-timing-harness.md` ("Terms", "Machine state",
"Measurement method", "Testing plan": "Timing plumbing"), decision
D-41 in `plan/decisions.md`, and the doc comments of what step t2b
added to `spinext/crates/spinext-timing` (`workloads`, `gpu_probe`,
`run`, `state`'s `items()` and `names()`, the `run` subcommand).

A test that fails on the code as it is, is a finding: report it
first, keep the test (`#[ignore]` with the reason only if it would
block "Must pass"), and do not bend the expectation to the code. A
doc that does not say enough to derive an expectation is a finding.

## Build

New test files under `spinext/crates/spinext-timing/tests/`.

1. **Pure parts, every host** (no GPU): the functions that turn
   observations into rows of `runs.tsv`, `samples.tsv` and
   `summary.tsv` (round trip through `tsv`'s readers; the summary's
   figures from hand-made samples of two and three runs against
   hand-computed medians, quartiles, pooled median and slow share;
   a single run marked as the docs say); the paced grid (which
   slots are probe slots; a frame whose end passes its slot's end
   is counted missed and the next frame starts at the next slot;
   no timed frame in a probe slot), driven with a fake clock if the
   API allows it, and if it does not, say so as a finding; the
   rotation of block order by the number of runs already present;
   the work factors' thread counts against `PROBE_THREADS`.
2. **D-41, every host and macOS:** `items()` contains no process
   name: with a hand-made state holding made-up client names
   ("alpha-app", "beta-helper") and a made-up frontmost name, the
   items hold the count and whether the frontmost app is the
   harness, and none of the made-up names appears in any item's
   name or value; `names()` holds them. On macOS, a real `state`
   read: every name `names()` returns is absent from `items()`
   (assert without printing the names).
3. **GPU, macOS, only with `SPINEXT_REQUIRE_METAL=1`** (otherwise a
   skip line and a pass), each in a child process with a timeout,
   in the way `spinext-metal/tests/harness` does it or by running
   the binary (`env!("CARGO_BIN_EXE_spinext-timing")`) as a child:
   - the GPU probe at factors 1, 2 and 4, eleven times each,
     alternated: the median GPU time at factor 4 is above factor
     2's and factor 2's above factor 1's, and factor 4 over factor
     1 lies between 2 and 6 (state why the bounds are wide: fixed
     cost per command buffer and clock changes);
   - one `run` of the smallest block selection the command line
     allows into a temporary directory: exit 0; the four files
     exist; every sample row that has GPU start and end has start
     below end and both within its wall span (converted with the
     file's timebase), for the block kinds the docs say it holds
     for; probe rows before and after each block are present, and
     cadence probe rows in a paced block; no name from
     `names.local.tsv` appears in the other three files; a second
     `run` into the same directory appends run 2 and the summary's
     `runs` column reads 2;
   - a run whose pixel check is made to fail cannot be provoked
     from outside: say so, and test the comparison function
     directly if it is exposed.

## Mutations

Each run, read, restored (`cmp` against a copy under
`/private/tmp/claude-501/s/206079216828/scratchpad/t2bt/`, then
`touch`) and recorded in the test's doc comment, or "Not caught"
with the reason. Rust only, in `spinext-timing`, and **never the
probe kernel, its dispatch sizes, its buffer length, or anything a
kernel is given**. Candidates: `items()` including the frontmost
name; the client count off by one; a probe slot also carrying a
timed frame; a missed frame not counted; the summary's median
taken over pooled samples in place of run medians; GPU start and
end swapped when written; the rotation not applied; the second
run overwriting the first.

## GPU work

Under the lock directory
`/private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock`
(`until mkdir <lock> 2>/dev/null; do sleep 15; done`, `rmdir` after,
also on failure), one GPU command at a time. A GPU case that times
out twice on the same code stops the work.

## May change

New test files under `spinext/crates/spinext-timing/tests/`.
Production files only for a mutation, restored. Nothing else.

## Must pass

From the worktree root, each read to its end:

- `cargo fmt --check -p spinext-timing`;
- `cargo clippy --offline --workspace --all-targets -- -D warnings`;
- `cargo clippy --offline --target aarch64-linux-android -p spinext-timing --all-targets -- -D warnings`;
- `cargo test --offline --release -p spinext-timing` (no GPU
  variable): 0 failed, 0 ignored unless a finding;
- under the lock, with `SPINEXT_REQUIRE_METAL=1`, the GPU test file
  three times: 0 failed each time;
- `git --no-pager diff --no-ext-diff --stat` shows no production file.

## Reply

At most 300 words: findings first; the tests by file with counts;
every mutation with caught or not caught; the three GPU runs;
Must pass results; lines starting `Friction:`.
