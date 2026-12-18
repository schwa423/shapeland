# tl1: the timeline's model (design/014, step tl1)

Design: `design/014-spinext-timeline.md` (approved, D-61: the picks
on Q1 to Q6; steps tl0 to tl3 are built now, tl4 and tl5 are held).
Read all of it; build exactly its step **tl1**: `model::timeline`
in `spinext-metal` (values, the poll over a completion trait,
`wait_until`, the slot states, pending releases, the staging
choice), pure Rust, compiled on every host, with **no renderer
change**: nothing in `renderer.rs` or any other existing source
file calls it yet (beyond the module declaration). The model covers
the whole design, tl4's and tl5's states included, since the model
is what their later steps are checked against; say so in its docs.
You do not commit.

## Points for this brief

- The model is the specification the renderer is moved onto in
  tl2: write its invariants (the design's I1, I2, I3 and any
  others it names) as functions a test can call after every
  operation, and keep every operation total (an `Err` or a
  documented panic for a misuse, as the design says).
- The completion trait must let a test deliver completions in any
  order the design says one serial queue allows, and no other.
- A separate test agent writes the step's tests (the Testing
  plan's seeded sequences). You add only the unit tests you need
  (D-19: each with a mutation shown failing, restored with `cp`,
  `touch`, `cmp`).
- No `.metal` file, no kernel, no GPU command, no counter's
  meaning, no existing test, no `design/`, `plan/`, `SPEC.md`,
  `COUNTERS.md`. If the model cannot be written as the design
  states (a contradiction, a state the design does not define),
  stop that part and report it with the design's sentence.

## Rules

- Work only in `/Users/josh/code/shapeland/.claude/worktrees/spinext`;
  start every command with `cd` to it. No commit, push, stash,
  branch switch or `git add`. `--no-pager --no-ext-diff` on every
  `git diff`. `--offline` with cargo; no new crate. `python3 -I`.
  Never `cargo fmt` without `--check`; format your files with
  `rustfmt --edition 2024 --config skip_children=true`. No em-dash
  or Unicode ellipsis in code comments.
- **No benchmarking, no window**: no `spinext-timing run`,
  `compare`, `demo` or `app`, no `open`.
- Do not read `/Users/josh/fuchsia` or `spinext/spec-check/`. No
  downloads, no web.
- Foreground commands are cut off after about 3 minutes and macOS
  has no `timeout`: long commands run in the background with a log
  under `/private/tmp/claude-501/s/206079216828/scratchpad/tl1/`.
  Finish every check before replying; leave no process.

## Must pass

`cargo fmt --check`; `cargo clippy --offline --workspace
--all-targets -- -D warnings`; `cargo clippy --offline --target
aarch64-linux-android -p spinext-metal --all-targets -- -D
warnings`; `cargo doc --offline --no-deps -p spinext-metal`
without warnings; `cargo test --offline --release -p spinext-metal`
(no GPU; counts; every existing test unchanged); `git --no-pager
diff --no-ext-diff --stat` (only the module declaration in existing
files) and the list of new files.

## Reply (at most 250 words)

The model's types and operations; its invariant functions; how
completion order is constrained; your mutations; Must pass with
counts; anything in design/014 the model contradicts or leaves
undefined.
