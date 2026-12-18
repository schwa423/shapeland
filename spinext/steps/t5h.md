# t5h: the two guards (D-45), where run files live (D-46), checksums of samples (D-47)

Read `spinext/steps/README.md` first; it is binding, and where it
differs from this brief the brief wins. Then decisions D-44 to D-47
in `plan/decisions.md`, `design/009-spinext-timing-harness.md`
("Measurement method": A/B, Established, What is judged, Two guards,
Files, What is committed), PROGRESS.md's entries from t5 on, and
`spinext/crates/spinext-timing` (`compare`, `run`, `tsv`, `stats`).
You commit nothing. No `.metal` change, nothing in `spinext-metal`,
no window. No new dependency.

## Build

1. **Drift guard.** A block's probes drift when at least one of its
   probe rows meets the established rule between the two builds
   (enough runs, interval excludes 1, ratio outside the band). Every
   non-probe, non-paced row of such a block gets the verdict
   `drift` and is not judged. The printed table's counts gain
   `drift N`; a section lists the blocks withheld with the probe
   rows that caused it (ratio, interval), and says the remedy is
   more runs. The existing 'machine drift' listing uses this same
   test (one criterion, stated once in the docs).
2. **Near-zero guard.** A non-probe, non-paced row whose median of
   run medians is under the floor (1 µs; `near_zero_floor_us` in the
   header of `compare.tsv`, a field of the rule's parameters or
   beside them) in either build, or is not positive, gets the
   verdict `near zero` and is not judged; counts gain `near zero N`.
   If rows exist whose unit is not microseconds (shares), say how
   the floor treats them and why.
3. **Order of verdicts**, documented on `Verdict` and `compare_rows`:
   probe, paced, not enough runs, near zero, drift, then established
   or not.
4. **Where files live (D-46).** `compare`'s default directory is
   `target/timing-data/<name>/` under the workspace root (found as
   the harness already finds it for `build-rev.sh`'s output, or
   from the current directory: say which and what happens outside a
   checkout); `--out` still overrides. `run`'s `--out` is unchanged.
   A subcommand or flag that copies what is committed
   (`compare --export DIR NAME`, or as you find simplest): copies
   `compare.tsv` and each build's `runs.tsv` and `summary.tsv` (not
   `samples.tsv`, never `names.local.tsv`) into
   `spinext/reports/data/<name>/`, refusing to overwrite.
5. **Checksums (D-47).** The header of `summary.tsv` records the
   SHA-256 (lower-case hex) and size in bytes of the `samples.tsv`
   it was computed from; the header of `compare.tsv` records both
   builds'. `compare --summarize DIR`, before rewriting, compares
   the files on disk with the values an existing `compare.tsv`
   records and prints `samples match` or which differ (and still
   summarizes). SHA-256 from the system library on macOS
   (`CC_SHA256` or the streaming `CC_SHA256_Init/Update/Final` of
   CommonCrypto, by FFI with SAFETY comments, the file read in
   bounded chunks); on other hosts the value is `-`. A unit test
   against the known digests of the empty input and of "abc".
6. Unit tests of your own for 1, 2, 3 and 5 on hand-made data, each
   with a mutation run, read and restored (D-19).

## Stored comparisons re-summarized (the step's result; no new timing runs)

Copies of the six stored comparisons are in `target/timing-data/`:
`t5-aa`, `t5-busy05-warmup-sized`, `t5f-busy05`, `t5f-busy25`,
`t5g-aa`, `t5g-busy05`. Copy each again to
`/private/tmp/claude-501/s/206079216828/scratchpad/t5h/` and
summarize the copies there with the new code (do not write into
`target/timing-data/`). For each: counts by verdict; the rows
established, with ratio and interval; the blocks withheld for drift
and the rows that had been established there; the rows marked near
zero. State plainly whether, in the three same-build comparisons
(`t5-aa`, `t5g-aa`, and the untouched rows of the busy checks), any
back-to-back row is still established, and which.

## GPU work

Only `gpu_run`'s tests and one small end-to-end check (a
`compare --runs 2` of the working tree's binary against itself with
a small block selection into the scratchpad, then `--summarize` and
the export into a scratch directory, not the repository), under the
lock directory
`/private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock`
(`until mkdir <lock> 2>/dev/null; do sleep 15; done`, `rmdir`
after, also on failure), one GPU command at a time.

## May change

Files under `spinext/crates/spinext-timing/src/`. Existing tests of
the crate where a documented form changes (verdict set, counts
line, headers), each named in your reply. Nothing else; nothing
written under `spinext/reports/` or `target/timing-data/`.

## Must pass

From the worktree root, each read to its end:

- `cargo fmt --check -p spinext-timing`;
- `cargo clippy --offline --workspace --all-targets -- -D warnings`;
- `cargo clippy --offline --target aarch64-linux-android -p spinext-timing --all-targets -- -D warnings`;
- `RUSTDOCFLAGS="-D warnings" cargo doc --offline --no-deps -p spinext-timing`;
- `cargo test --offline --release -p spinext-timing`: 0 failed, 0 ignored;
- under the lock, `SPINEXT_REQUIRE_METAL=1 cargo test --offline --release -p spinext-timing --test gpu_run`: 0 failed, 0 ignored;
- the end-to-end check: exit 0; the checksum in each header equals
  `shasum -a 256` of the file; `samples match` printed; after one
  byte appended to a copy's `samples.tsv`, the mismatch is named;
  the export holds exactly the five small files and refuses a
  second time;
- no name from a `names.local.tsv` in any other file you wrote
  (assert without printing);
- `git --no-pager diff --no-ext-diff --stat` shows only files under
  "May change".

## Reply

At most 300 words: choices made; the six re-summaries as above;
existing tests edited; Must pass results; `Friction:` lines.
