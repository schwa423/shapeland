# The sort study's probe

`sort_fields.rs` is the check behind "Technique 1, checked on the CPU
model" in [../gpu-sort-study-findings.md](../gpu-sort-study-findings.md).
It is a test file, not part of the workspace: copy it to
`spinext/crates/spinext-metal/tests/` in a scratch worktree and run
`cargo test --offline --release -p spinext-metal --test sort_fields -- --nocapture`
(no GPU). It changes no production code.
