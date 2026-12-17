# e2b: restate one upload count (after design/008's e2)

You are a test agent. Read `spinext/steps/README.md` (binding) and
`spinext/crates/spinext-metal/tests/gpu_frame_cost.rs`
(`added_raster`).

Step e2 made emit and count run one thread per item
(`design/008-spinext-emit-items.md`): a queued fill now also
uploads its item table, 8 bytes per item
(`spinext_core::layout::BatchItem`). `added_raster` fails because
it states the upload of the frame that adds one raster as it was
before (the builder reports 61,208 bytes expected, 62,816 now).

Restate the test so that it states the new behaviour from the
design, not from the observed number: derive the expected bytes
from the scene (the frame's tables as before, plus the added fill's
segments, its items counted by the model
(`spinext_metal::model::testing`), and whatever else the flush
uploads for one fill), or, where the test already derives its
figure, add the items' term. If the difference between old and new
is not exactly 8 bytes times the added fill's item count plus
alignment the code documents, do not paper over it: report the
unexplained part. Show one mutation the restated test catches (for
example the item table uploaded twice, in `src/renderer.rs`,
restored with `cmp` and `touch` under the GPU lock).

Change only `tests/gpu_frame_cost.rs`. You commit nothing; never
`git stash`, `git checkout`, `git restore`, `git add -A`; never
`cargo fmt` without `--check`; every `git diff` with
`--no-ext-diff`. `--offline`. GPU lock:
`until mkdir /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock 2>/dev/null; do sleep 20; done`,
`rmdir` after, also on failure.

Must pass: `rustfmt --check --edition 2024` on the file;
`cargo clippy --offline -p spinext-metal --all-targets -- -D warnings`;
under the lock
`SPINEXT_REQUIRE_METAL=1 cargo test --offline -p spinext-metal --release --test gpu_frame_cost`.

Reply in at most 100 words: how the expected bytes are derived, the
old and new figures, the mutation.
