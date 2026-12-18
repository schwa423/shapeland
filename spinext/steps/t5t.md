# t5t: tests of `compare`, the guards, the checksums and the busy-loop aid (design/009, step t5 as amended)

You are a test agent: you write tests from the design and the
documented contracts, not from function bodies, and you change no
production code except for mutations, which you restore. Read
`spinext/steps/README.md` first (binding; this brief wins where they
differ), then `design/009-spinext-timing-harness.md` ("Measurement
method" in full; "Testing plan"), decisions D-44 to D-47, and the
doc comments of `spinext/crates/spinext-timing`'s `compare`,
`checksum`, `workloads::busy` and the `compare` subcommand. The
builders' unit tests in those modules exist; do not repeat them,
and say which contracts they already cover.

A test that fails on the code as it is, is a finding: report it
first, keep the test (`#[ignore]` with the reason only if it would
block "Must pass"), and do not bend the expectation to the code. A
doc too thin to derive an expectation from is a finding.

## Build

New files under `spinext/crates/spinext-timing/tests/`.

1. **`compare_rows` and `compare_file` on hand-made data, every
   host** (records built through the public types or by writing
   small `runs.tsv` and `samples.tsv` files and reading them back):
   the verdict order of the docs, one case per verdict, including a
   row that would meet the rule in a drifting block, in a paced
   block, under the floor, and with too few runs; a share row under
   the floor that is positive stays judged; the slow shares against
   A's reference and Fisher's p in both directions against values
   computed by hand; missed frames and E-core shares on a paced
   row; a row present in one build only is absent; `write` then
   `read` round trip; `report_lines` counts add up to the rows.
2. **The rule's behaviour through `compare_rows` on synthetic runs**
   (seeded, the crate's own generator): two builds drawn from one
   distribution with 3% run-to-run spread, 100 rows: at most 5
   established; B shifted by 5% at 16 runs: at least 90 of 100
   established with ratios within 1.03 to 1.07; a block whose probe
   rows are shifted by 30% in B: none of its rows established, all
   `drift`.
3. **`order`, `parse_compare_args`** (A B B A for even N, an odd N
   refused or handled as the docs say; `--b-arg`, `--out`, `--name`,
   `--summarize`, `--export`, unknown arguments).
4. **Checksums, macOS:** digests of a file of 0 bytes, of "abc",
   and of a file longer than two chunks against `shasum -a 256`
   run as a child; on other hosts the documented `-`.
5. **Through the binary, without the GPU:** `compare --summarize`
   on a hand-made directory (two builds, 16 tiny runs each) writes
   `compare.tsv` with both samples checksums; a second summarize
   prints `samples match` and rewrites the same bytes; one sample
   value changed in place (same length) is named as a mismatch;
   `--export` copies exactly `compare.tsv` and each build's
   `runs.tsv` and `summary.tsv`, never `samples.tsv` or
   `names.local.tsv`, and refuses a second time.
6. **GPU, only with `SPINEXT_REQUIRE_METAL=1`** (else a skip line
   and a pass), child processes with timeouts, under the lock: one
   `compare --runs 2` of the test binary against itself with the
   block selection `b2b:glyph` plus one paced block: exit 0; the
   order A B B A in the log; rows of the paced block `paced`, probe
   rows `probe`, the whole-frame rows `not enough runs`; with
   `--b-arg` giving the busy loop at 0.25 the B build's
   `frame_wall` median above A's in `compare.tsv` (ratio between
   1.1 and 1.5; state why wide).

## Mutations

Each run, read, restored (`cmp` against a copy under
`/private/tmp/claude-501/s/206079216828/scratchpad/t5t/`, then
`touch`), recorded in the test's doc comment or as "Not caught"
with the reason. Rust only, in `spinext-timing`, never anything a
kernel is given. Candidates: the ratio inverted (A over B); the
band's test dropped; near zero testing one build only; drift
applied to paced rows; `--export` copying `samples.tsv`; the
checksum taken of the path's text, not the file; `order` giving
A B A B; Fisher's direction swapped.

## GPU work

Under the lock directory
`/private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock`
(`until mkdir <lock> 2>/dev/null; do sleep 15; done`, `rmdir`
after, also on failure), one GPU command at a time. A GPU case that
times out twice on the same code stops the work.

## May change

New test files under `spinext/crates/spinext-timing/tests/`; the
stale sentence in `tests/workloads.rs`'s module doc that says the
paced grid cannot be tested with a fake clock (replace it with what
is true now, and add two or three direct tests of `workloads::grid`
from its docs). Production files only for a mutation, restored.

## Must pass

From the worktree root, each read to its end:

- `cargo fmt --check -p spinext-timing`;
- `cargo clippy --offline --workspace --all-targets -- -D warnings`;
- `cargo clippy --offline --target aarch64-linux-android -p spinext-timing --all-targets -- -D warnings`;
- `cargo test --offline --release -p spinext-timing`: 0 failed, 0 ignored unless a finding;
- under the lock, with `SPINEXT_REQUIRE_METAL=1`, the new GPU test
  file twice: 0 failed each time;
- `git --no-pager diff --no-ext-diff --stat` shows no production file.

## Reply

At most 300 words: findings first; the tests by file with counts;
every mutation with caught or not caught; Must pass results;
`Friction:` lines.
