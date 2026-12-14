# sort-gate: the sort's GPU tests run only when asked for (D-21)

Read `spinext/steps/sort-rules.md` (binding) and D-21 at the end of
`plan/decisions.md`.

## Change

In `spinext/crates/spinext-sort/tests/metal.rs`, a GPU case now runs
only when `SPINEXT_REQUIRE_METAL=1` is set. With it unset, each case
prints one skip line to standard error naming the variable and passes,
without starting a child process or touching Metal, whether or not a
device exists. With it set, behaviour is as today (a case fails if
there is no device). The `child` test is unchanged. No case, assertion
or timeout changes; nothing else in the file changes.

Update to match: the file's module doc; the "Running the suite" part
of `spinext/crates/spinext-sort/README.md` (what runs with and without
the variable, and the times: the GPU file is about 7 minutes in
release and 37 in debug on the M1 Max); a comment in
`scripts/presubmit.sh` saying presubmit and CI leave the variable
unset and when to set it (comment only; no command changes); and any
other place in the crate that says the GPU cases run whenever a device
exists (grep for it; `src/lib.rs`, `examples/measure.rs`). If another
test file in the crate starts GPU work, say so in your reply and gate
it the same way.

## May change

`spinext/crates/spinext-sort/tests/metal.rs`, its `README.md`, doc
comments in its `src/` and `examples/`, the comment in
`scripts/presubmit.sh`. Nothing else. Another agent is writing
`design/006-spinext-metal.md` in this worktree: do not touch it, and
do not use `git add -A`, `git stash` or `git checkout` on paths you do
not own. You commit nothing.

## Must pass

- `cargo fmt --check` and
  `cargo clippy -p spinext-sort --all-targets -- -D warnings`
- `cargo test -p spinext-sort` with the variable unset: every file
  passes, `tests/metal.rs` finishes in seconds, and its output has one
  skip line per GPU case. Give the file's wall time and the count of
  skip lines.
- `SPINEXT_REQUIRE_METAL=1 cargo test -p spinext-sort --release --test metal -- count_one_block lookback_sort_few_keys setup_matches_cpu`:
  the three run on the GPU and pass.
- `SPINEXT_REQUIRE_METAL=1 cargo test -p spinext-sort --release`
  (about 7 minutes): the same pass count as before your change (188
  in all, 133 in `tests/metal.rs`).
- Do not run the debug GPU file.

Reply in at most 150 words: what changed where, the Must pass
results with the numbers asked for, `Friction:` lines.
