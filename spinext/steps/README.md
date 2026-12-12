# Rules for builders

You are building one step of Spinext. Your brief is one file in this
directory. These rules apply to every step.

1. Work only in the git worktree
   `/Users/josh/code/shapeland/.claude/worktrees/spinext`. Use absolute
   paths; a `cd` may not persist between your commands.
2. Change only the files your brief lists under "May change". If the
   step cannot be done without changing another file, stop and say so in
   your reply.
3. Do not commit, stash, switch branches or push. The main session
   commits your work after checking it.
   Every `git diff` you run must carry `--no-ext-diff` (for example
   `git --no-pager diff --no-ext-diff --stat HEAD`): this machine's git
   configuration otherwise opens a GUI diff tool, which blocks your
   command and prints nothing.
4. Do not read Spinel's source (anything under `/Users/josh/fuchsia`).
   Work from `spinext/SPEC.md`, `design/003-spinext.md` and the research
   notes in `research/`.
5. Never weaken, skip or delete a test or check to make it pass. If you
   believe a test is wrong, leave it and explain in your reply.
6. Code style: `cargo fmt`; `cargo clippy --all-targets -- -D warnings`
   must be clean for the crates you touch. In code comments use no
   em-dashes and no Unicode ellipsis. Comments say what the code does or
   why, never how it came to be written.
7. Tests are deterministic: fixed seeds, no wall-clock, no network.
8. Dependencies: only those the brief names. If you need another, it
   must be permissively licensed and widely used; name it in your reply.
9. Crates live in `spinext/crates/<name>`, use the workspace's package
   settings (`version.workspace = true` and so on, as `crates/damage`
   does), and depend on no crate under `crates/`.
10. Before replying, run every command in your brief's "Must pass"
    section and paste the last lines of each result.

Reply in at most 250 words: what you built, the "Must pass" results,
anything unfinished or uncertain, any dependency you added, and lines
starting `Friction:` for anything that slowed you down.
