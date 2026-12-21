# h2-t: tests and skeletons for single validation (design/018 step h2; side branch, D-83 item 3)

You are the test agent (D-19: tests come from a different agent
than the implementation). You work **only in the worktree
`/Users/josh/code/shapeland/.claude/worktrees/spinext-018`**
(branch `spinext-018`); start every command with `cd` to it. That
branch is never merged before the owner approves design/018. You
do not commit.

Read `design/018-spinext-level-crossing.md` (Draft): section 3
("Validation done twice") in full, the steps table's row h2,
"Expected per block" rows h2, the testing plan;
`design/017-spinext-gpu-transform.md` "Kernels" and "Byte
equality" as far as section 3 cites them; the code:
`spinext/crates/spinext-core/src/flat.rs` (`validate_flat`,
`validate_placed`, `FlatFigures`, `Placed`, `PlacedBounds`),
`flat_renderer.rs` (`FlatRenderer`),
`spinext/crates/spinext-retain/src/layer.rs` (`request_flat`,
`commit_flat`, `Make`, the pending uploads),
`spinext/crates/spinext-metal/src/renderer.rs` (`upload_flat`,
`rasterize_placed_all`), `spinext/crates/spinext-timing/src/demo/frame.rs`
(where the demo validates and requests), and the existing tests
`spinext-retain/tests/flat_layer.rs`, `flat_layer_kept.rs`, the
testkit's shared flat-renderer cases and how the three renderers'
test files call them. **The "Rules (also for steps o2 and o3)"
section of `spinext/steps/o1.md` binds you**, with this
worktree's path, logs under
`/private/tmp/claude-501/s/206079216828/scratchpad/h2-t/`, and
for every test run `SPINEXT_CORPUS` and `SPINEXT_BENCH_SCENES`
set as your prompt says. Two more rules: never read, `cat`,
`head` or glob over a `names.local.tsv`; a mutation of what
feeds a kernel runs only against CPU-side tests.

## What you write

1. **Skeletons** of every name section 3 gives, with the exact
   signatures of its code block: in `spinext-core`,
   `CheckedFlat` (`new`, `path`, `figures`), `CheckedPlaced`
   (`new`, `placed`, `bounds`, `fits`), the private `FigureKey`,
   and the two `FlatRenderer` methods `upload_checked` and
   `rasterize_checked_all` **with the default bodies the document
   shows** (they are the specification for `cpu` and `simd`, so
   they are real, not `todo!()`); in `spinext-retain`,
   `request_flat_checked` and `Make::PlacedChecked`. The
   constructors' and `fits`' bodies, `request_flat_checked`, the
   handling of `Make::PlacedChecked` in `commit_flat`, and
   `metal`'s overrides are the builder's: `todo!()` or absent.
   The suite must stay at 0 failed with your tests ignored.
2. **Tests**, in new files only, each marked `#[ignore = "h2"]`
   unless it passes on the skeletons:
   - `spinext-core/tests/flat_checked.rs`: `CheckedFlat::new`
     equals `validate_flat` in value and in error over valid and
     invalid paths (take the invalid ones from the cases the
     existing validation tests use; do not edit those tests);
     `CheckedPlaced::new` equals `validate_placed` likewise;
     `fits` is true for the figures the witness was made from and
     false when each one of `segments`, `q_max` (each component),
     `stored_box` (each component), `lx`, `ly` is changed alone,
     and true when a field `validate_placed` does not read is
     changed.
   - `spinext-retain/tests/flat_layer_checked.rs`, with a
     recording renderer of your own (as `flat_layer.rs` has):
     a frame whose placed misses are all `Make::PlacedChecked`
     makes exactly one `rasterize_checked_all` and no
     `rasterize_placed_all`, in request order; a mixed frame
     makes exactly one `rasterize_placed_all` in request order
     with the checked ones unwrapped; a frame of unchecked misses
     makes today's one call; pending uploads go through
     `upload_checked` (for `request_flat` and
     `request_flat_checked` alike); `request_flat_checked` with a
     witness whose `figures().level` differs from the frame's
     level by one bit is refused with `Error::InvalidFlatPath`
     and nothing is held (counts and a following frame show it);
     with levels kept 2 the same holds on a return to the kept
     level.
   - The shared case, where the testkit's shared flat-renderer
     cases live (a new function in a new file of
     `spinext-testkit/src` if the existing file is one of the
     protected ones: say which you did), called from a new test
     file of each renderer crate (`cpu`, `simd`, and `metal`
     under `SPINEXT_REQUIRE_METAL=1`): the checked path gives the
     same rasters (byte for byte) and the same ids as the
     unchecked path on the same fills; a `CheckedPlaced` made
     from other figures (one that does not `fit`) is refused with
     `Error::PlacedOutOfRange` and nothing is retained (a
     following batch gets the ids it would have got).
   - `spinext-timing/tests/demo_second_checked.rs`: the demo's
     second preparation on `cpu` and `simd` gives byte-equal
     frames and equal counts to what it gives today over the
     snippet scene's zoom, crossing and return frames (record
     today's values through the public surface in the test
     itself, from the unchecked path if the builder keeps one, or
     assert equality between `cpu` and `simd` and with the first
     preparation's frame within the bound the existing
     `demo_second.rs` uses); a `metal` twin in a `gpu_` file.
3. Hand-computed expected values wherever a figure is asserted;
   a throwaway implementation to show the tests can pass and that
   the testing plan's h2 mutations are caught (`fits` ignoring
   `lx`; `request_flat_checked` ignoring the level; a mixed frame
   sent to `rasterize_checked_all`), removed before you finish
   (restore with `cp`, `touch`, `cmp`).

Edit no existing test and no protected file. If section 3 is
open or contradicts the code (a signature that cannot be written
as shown, a default body that cannot compile, an existing test
that the design's `commit_flat` would break), **stop and report
the exact point with file and line; do not choose**.

## Must pass

`cargo fmt --check`; `cargo clippy --offline --workspace
--all-targets -- -D warnings`; android clippy of the crates you
touched; `cargo test --offline --release --workspace
--no-fail-fast`; the GPU suites of `spinext-metal` and
`spinext-timing` with `SPINEXT_REQUIRE_METAL=1` under the lock.
0 failed; report the counts and how many tests are ignored for
h2. Then the new tests under `--ignored`: each fails at a
`todo!()` or a missing behaviour, none passes by accident (list
any that pass and why).

## Reply (at most 300 words)

Skeletons by file; test files and what each asserts; which
mutations the throwaway implementation's tests caught; Must pass
counts; anything open, contradictory or left out.
