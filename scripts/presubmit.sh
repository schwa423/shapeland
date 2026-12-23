#!/bin/sh
# Copyright 2026 the Shapeland Authors
# SPDX-License-Identifier: Apache-2.0 OR MIT
#
# Local presubmit: run before every commit (CLAUDE.md). CI runs the same.
set -eu

cd "$(dirname "$0")/.."

# Without `--all`: that flag also formats path dependencies outside the
# workspace (third_party/fuchsia), which are copies kept as they came.
# Every workspace member is still checked.
echo "== cargo fmt --check" && cargo fmt --check
echo "== cargo clippy"      && cargo clippy --workspace --all-targets -- -D warnings
# Presubmit and CI leave SPINEXT_REQUIRE_METAL unset, so GPU tests print
# a skip line and pass (decision D-21). Set it to 1 when a change touches
# a GPU crate and at each milestone's closing check; the sort's GPU tests
# then take about 7 minutes in release and 37 in debug on the M1 Max.
echo "== cargo test"        && cargo test --workspace --no-fail-fast
echo "presubmit OK"
