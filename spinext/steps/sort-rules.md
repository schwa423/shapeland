# Rules for builders of the sort

You are building one step of the GPU radix sort that
`design/004-spinext-sort.md` describes. Your brief is one `sort-N.md`
file in this directory. These rules apply to every sort step. They
replace `README.md` in this directory, which is for the main run.

1. Work only in the git worktree
   `/Users/josh/code/shapeland/.claude/worktrees/spinext-sort` (branch
   `spinext-sort`). Use absolute paths; a `cd` may not persist between
   your commands. Another worktree beside it, `spinext`, belongs to
   other builders: do not touch it.
2. Change only the files your brief lists under "May change". If the
   step cannot be done without changing another file, stop and say so
   in your reply.
3. Do not commit, stash, switch branches or push. The main session
   commits your work after checking it.
   Every `git diff` you run must carry `--no-ext-diff` (for example
   `git --no-pager diff --no-ext-diff --stat HEAD`): this machine's git
   configuration otherwise opens a GUI diff tool, which blocks your
   command and prints nothing.
4. **Read no sort implementation.** Not Fuchsia's (nothing under
   `/Users/josh/fuchsia`), not one derived from it, not any GPU or CPU
   radix sort from the web, a crate's source or a registry cache, and
   not the implementations `research/radix-sort-survey.md` lists. Do
   not search the web for sort code. Your sources are
   `design/004-spinext-sort.md`, `research/radix-sort.md`,
   `research/radix-sort-fuchsia.md` and
   `research/radix-sort-survey.md`. If they do not tell you enough,
   stop and say exactly what is missing; a researcher extends the
   notes. Apple's Metal documentation and the `objc2-metal` crate's
   own docs and source are allowed: they are the API, not a sort.
5. Download nothing except crates your brief names as dependencies.
6. Never weaken, skip or delete a test or check to make it pass. If
   you believe a test is wrong, leave it and explain in your reply.
7. Code style: `cargo fmt`; `cargo clippy -p spinext-sort --all-targets
   -- -D warnings` must be clean on Rust 1.100.1 (which rejects
   `chunks_exact(N)` with a constant `N`; use `as_chunks::<N>().0`). In
   code comments and docs use no em-dashes and no Unicode ellipsis.
   Comments say what the code does or why, never how it came to be
   written. Plain prose: no coined metaphors, no intensifiers. Each
   source file starts with the two-line licence header the other
   `spinext/crates` files carry.
8. Tests are deterministic: fixed seeds, no wall-clock in a pass or
   fail decision (a timeout that kills a hung child process is the one
   exception), no network.
9. The crate is `spinext/crates/spinext-sort`. It uses the workspace's
   package settings (`version.workspace = true` and so on, as
   `spinext/crates/spinext-core` does) and depends on no other crate in
   this repository. You may read the other `spinext/crates` for
   conventions.
10. From the first kernel on (sort-2 and later), design/004's
    "Protecting the machine" binds you: every GPU test runs in a child
    process with a timeout and is killed when it expires; kernels have
    bounded loops; Metal API and shader validation are on; GPU tests
    run one at a time. **If a GPU test times out twice on the same
    kernel, stop and report; do not try a third time.** Before a new
    kernel first runs, say so in a file named in your brief so the main
    session can commit first, if the brief asks for that.
11. Run Python, if you use it, as `python3 -I`. In zsh an unquoted
    variable holding several arguments is passed as one argument.
12. Before replying, run every command in your brief's "Must pass"
    section and paste the last lines of each result.

Reply in at most 350 words: what you built, the "Must pass" results,
anything unfinished or uncertain, any dependency you added, anything
the notes did not tell you, and lines starting `Friction:` for anything
that slowed you down.
