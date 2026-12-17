# t2bf: cadence probes survive late frames; the paced grid made testable (findings of t2bt)

Read `spinext/steps/README.md` first; it is binding, and where it
differs from this brief the brief wins. A step that only fixes: you
may add unit tests of your own, each with a mutation listed (D-19).
You commit nothing. No kernel (`.metal`) change, nothing in
`spinext-metal`.

Findings of the t2bt test agent in `spinext/crates/spinext-timing`:

1. **Cadence probes are dropped when frames run late.** In a paced
   block every 30th slot is a probe slot (design/009 "Terms", D-40);
   when a late frame skips slots, a skipped probe slot's probe is
   lost, so a block of 60 timed frames at a 2 ms period ran 0 or 1
   cadence probes in 4 of 8 runs. The probes exist to measure the
   state paced frames meet; they must not disappear exactly when
   frames run late.
2. The paced grid cannot be tested without real time: the host is
   private and takes no clock.
3. The docs do not name the per-block items `missed_frames` and
   `probe_slots`.

## Build

1. A probe owed for a skipped probe slot runs in the next slot that
   is taken, before any timed frame takes that slot (still never in
   the same slot as a timed frame); at most one probe is owed at a
   time (several skipped probe slots owe one). A block with at
   least 30 slots elapsed therefore runs at least one cadence
   probe, and the number run is at least the number of probe slots
   elapsed divided by the longest run of consecutive skipped
   slots plus one; state the exact rule you implement in the docs
   of the paced host so that a test can be written from it. Record
   in the block's items how many probes ran late (`probes_deferred`).
2. The grid's decisions (which slot a given time falls in; whether
   a slot is a probe slot; what the next action is, a timed frame,
   a probe, or a skip, given the slot of the last action and the
   time now; whether a frame that ended at a given time missed its
   slot) become pure public functions of numbers, with doc comments
   that define them, and the paced host calls them. No behaviour
   changes except item 1.
3. The docs of the paced block (or of `run`'s per-block items) name
   every per-block item it writes, with the form of its value.
4. Remove the `#[ignore]` from `cadence_probes_at_short_period` in
   `tests/gpu_run.rs` (the one edit of an existing test this brief
   allows, plus its doc comment's finding text restated as the
   rule now tested). If it still fails, stop and report: do not
   change its expectation.

Unit tests of the pure functions (yours, D-19), each with a
mutation: a skipped probe slot is owed; a probe never shares a slot
with a timed frame; two skipped probe slots owe one probe.

## GPU work

Under the lock directory
`/private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock`
(`until mkdir <lock> 2>/dev/null; do sleep 15; done`, `rmdir` after,
also on failure), one GPU command at a time.

## May change

`spinext/crates/spinext-timing/src/workloads/` (and `run.rs` for the
new item); `tests/gpu_run.rs` as item 4 says. Nothing else.

## Must pass

From the worktree root, each read to its end:

- `cargo fmt --check -p spinext-timing`;
- `cargo clippy --offline --workspace --all-targets -- -D warnings`;
- `cargo clippy --offline --target aarch64-linux-android -p spinext-timing --all-targets -- -D warnings`;
- `RUSTDOCFLAGS="-D warnings" cargo doc --offline --no-deps -p spinext-timing`;
- `cargo test --offline --release -p spinext-timing`: 0 failed, 0 ignored;
- under the lock, `SPINEXT_REQUIRE_METAL=1 cargo test --offline --release -p spinext-timing --test gpu_run`,
  five times: 0 failed, 0 ignored each time;
- under the lock, one `spinext-timing run --profile v1` of the
  default blocks into a scratch directory: exit 0, and for each
  paced-full block the probe slots, probes run and probes deferred;
- `git --no-pager diff --no-ext-diff --stat` shows only files under
  "May change".

## Reply

At most 200 words: the rule as implemented; the pure functions'
names; your unit tests and mutations; the five GPU runs; the run's
probe counts per paced-full block; Must pass results; `Friction:`.
