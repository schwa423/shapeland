# sort-2: Metal setup and the sort with a CPU-side count

## Goal

The first Metal code: a sorter that runs design/004's count, scan and
scatter kernels on the GPU for a count the caller knows on the CPU, and
passes the suite's direct cases on this machine (an M1). The indirect
form is sort-3; the measurements are sort-4. Correctness and safety of
the machine come first here; speed is not judged in this step.

Read `spinext/steps/sort-rules.md` again (rule 10 now applies),
`design/004-spinext-sort.md` whole, and the crate as sort-1 left it
(`spinext/crates/spinext-sort`: `src/model.rs` is the executable
statement of what each dispatch does, `src/suite.rs` the suite).

## What to build

1. **Dependencies**, for macOS only
   (`[target.'cfg(target_os = "macos")'.dependencies]`): `objc2`,
   `objc2-foundation` and `objc2-metal`, at the 0.6 / 0.3 / 0.3 lines
   already in `Cargo.lock`, with the smallest feature sets that
   compile. Every Metal item is behind `cfg(target_os = "macos")`, so
   the crate still builds and its CPU tests still run on Linux. Add
   nothing else without naming it in your reply.
2. **The sorter** (`src/metal.rs` or a module directory): created for a
   device and a maximum key count; owns its compute pipelines and its
   internal buffers; usable for many sorts. `sort` takes key buffer
   `A`, scratch buffer `B`, a count and `lo`, checks its arguments with
   the crate's existing checks before encoding anything, encodes the
   whole sort into a command buffer the caller supplies, and returns
   which buffer will hold the result. It does not commit or wait; the
   caller does.
3. **Kernels**, Metal Shading Language source inside the crate,
   compiled when the sorter is created: count, scan and scatter, as
   design/004's "Algorithm" section and `model.rs` define them. In the
   first version one GPU thread owns one block and processes its keys
   in order. Requirements:
   - every loop has a bound known before the loop starts (a block
     size, 256, a block count); no loop waits on a value another
     thread writes; no atomics are needed, so use none;
   - nothing is read or written past `count` in `A` or `B`, and the
     last partial block is handled by bounds in the kernel, not by
     padding;
   - the top digit's width is the pass's, not always 8;
   - block size is a parameter of the sorter (fixed at creation), so
     tests can use small blocks and sort-4 can vary it.
   The scan's structure is yours to choose within those requirements;
   say in your reply what you chose and what it costs for 2^24 keys.
   Check in Apple's Metal Shading Language specification which 64-bit
   integer types a compute kernel may use on this GPU and how buffers
   of them are declared; do not assume. If 64-bit integers are not
   usable, keys are pairs of 32-bit words and you say so.
4. **Running the suite on it.** Implement `suite::SorterUnderTest` for
   a test adapter that copies the suite's slices into Metal buffers
   (shared storage), encodes, commits, waits, and copies both buffers
   back whole, guards included. The suite has indirect cases that this
   step cannot pass honestly. Add one way for a sorter to declare that
   it has no indirect form (a trait method with a default of "has it"),
   and have the suite skip exactly the indirect cases for such a
   sorter, counted in the report under their own skip reason. Do not
   implement `sort_indirect` by reading the count on the CPU. Change
   nothing else in `suite.rs`; `tests/faulty.rs` and
   `tests/cpu_sorters.rs` must pass unchanged, and a new test shows
   that a sorter declaring no indirect form still fails every direct
   check a faulty sorter trips.
5. **Protecting the machine** (design/004, and rule 10):
   - Every test that touches the GPU runs its GPU work in a child
     process with a timeout, and the parent kills the child when the
     timeout expires and fails the test with a message naming the
     kernel or case. Re-running the test binary with an environment
     variable that selects one GPU case is an acceptable way to get a
     child process. GPU tests run one at a time (a lock, or one test
     function that runs the cases in sequence).
   - Metal API validation and shader validation are on in the child
     (`MTL_DEBUG_LAYER=1`, `MTL_SHADER_VALIDATION=1`, set by the parent
     in the child's environment), and a validation error fails the
     test.
   - A command buffer that ends in an error status fails the test with
     the error's text.
   - **If a GPU test times out twice on the same kernel, stop and
     report. Do not try a third time.**
   - **Before a kernel runs on the GPU for the first time, commit your
     work on this branch** (`git add spinext/crates/spinext-sort
     Cargo.lock && git commit -m "wip sort-2: before the first run of
     <kernel>"`). This is the one exception to rule 3, for this step
     only, so that a hang does not lose the work. Commit nothing else,
     never amend, reset or push, and leave your final state
     uncommitted on top of your last `wip` commit.
   - Start small: run each kernel alone first on a few keys with one
     block, compare with the matching `model.rs` function, and only
     then run the suite.
6. **Without a Metal device** (no default device, or not macOS) the
   GPU tests print a message and pass. With `SPINEXT_REQUIRE_METAL=1`
   the same condition fails them.
7. **Per-kernel tests**: each of count, scan and scatter against the
   model's function on the same input (the table after count; the
   table after scan; the destination buffer after scatter), at several
   block sizes including one whose last block is partial, for a digit
   of width 8 and a narrower top digit.
8. **The suite test**: `suite::run` on the Metal sorter at two block
   sizes (one small, one of the size you would use by default), with
   `SPINEXT_REQUIRE_METAL=1`. It must pass every direct check, and the
   only skips are the indirect ones and sizes above the sorter's
   maximum.
9. Update the crate README: what exists after this step, how to run
   the GPU tests, the environment variable.

## May change

`spinext/crates/spinext-sort/**` and `Cargo.lock`.

## Must pass

On Rust 1.100.1, from the worktree root, on this machine:

- `cargo fmt --all --check`
- `cargo clippy -p spinext-sort --all-targets -- -D warnings`
- `SPINEXT_REQUIRE_METAL=1 cargo test -p spinext-sort`
- `SPINEXT_REQUIRE_METAL=1 cargo test -p spinext-sort --release`
- the GPU tests run three times in a row with the same result
- `git --no-pager diff --no-ext-diff HEAD~N -- spinext/crates/spinext-sort/tests/faulty.rs spinext/crates/spinext-sort/tests/cpu_sorters.rs`
  (against `d886e31`) prints nothing
- no em-dash or Unicode ellipsis in the crate

In your reply also give: the MSL facts you checked and where; the
scan's structure and cost; the timeout you chose and the longest GPU
test's time; whether any validation message appeared at any point; how
many `wip` commits you made; and every `unsafe` block's reason in one
line each.
