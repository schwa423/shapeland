# Forma and surpass, copied from the Fuchsia tree

`forma/` and `surpass/` are copies of
`src/graphics/lib/compute/forma` and `src/graphics/lib/compute/surpass`
from the Fuchsia tree at revision `e96bde933af` (2026-12-03): each
crate's `Cargo.toml` and `src/`, and Forma's `README.md`. The GN and
Bazel build files are not copied. `LICENSE` is the Fuchsia tree's.

They are here so that Spinext's timing programs can measure Forma's
CPU renderer as a baseline (design/003, S3). Nothing else may depend
on them, and both are excluded from the workspace, so presubmit does
not format, lint or test them (its format check runs without `--all`
for that reason: the sources keep Fuchsia's formatting).

## Differences from the Fuchsia tree

No file under `src/` differs. In `forma/Cargo.toml`, the optional
dependencies of the `gpu` feature (`renderer`, a path that is not in
the Fuchsia tree, and a wgpu git revision) and the feature itself are
removed: Cargo resolves optional dependencies even when the feature is
off. `etagere` is removed with them: only the `gpu` renderer
uses it.

In `surpass/Cargo.toml`, `zerocopy` (with its `simd` feature) is
added: the `simd` modules use it, and Fuchsia's GN build supplies it
without the Cargo manifest naming it.
