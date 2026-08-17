#!/bin/sh
# Copyright 2026 the Shapeland Authors
# SPDX-License-Identifier: Apache-2.0 OR MIT
#
# Local presubmit: run before every commit (CLAUDE.md). CI runs the same.
set -eu

cd "$(dirname "$0")/.."

echo "== cargo fmt --check" && cargo fmt --all --check
echo "== cargo clippy"      && cargo clippy --workspace --all-targets -- -D warnings
echo "== cargo test"        && cargo test --workspace
echo "presubmit OK"
