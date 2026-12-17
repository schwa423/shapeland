#!/usr/bin/env bash
# Copyright 2026 the Shapeland Authors
# SPDX-License-Identifier: Apache-2.0 OR MIT
#
# Usage: spinext/scripts/build-rev.sh REV
#
# Builds commit REV's `spinext-timing` (release, --offline) in a temporary
# detached git worktree and copies the binary to target/timing-bin/REV
# (a `/` in REV becomes `_`). The commit is embedded in the binary through
# SPINEXT_TIMING_COMMIT. The temporary worktree is removed afterwards, also
# when the build fails. The caller's worktree, index and stash are not
# touched: the build reads only the temporary worktree, and its objects go
# to target/timing-bin/build, shared between builds to save time.
# (design/009, "Measurement method", A/B.)

set -euo pipefail

if [ "$#" -ne 1 ] || [ -z "$1" ]; then
    echo "usage: $0 REV" >&2
    exit 2
fi
REV=$1

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
SHA="$(git -C "$ROOT" rev-parse --verify --quiet "$REV^{commit}")" || {
    echo "build-rev: $REV is not a commit" >&2
    exit 1
}

OUT_DIR="$ROOT/target/timing-bin"
OUT="$OUT_DIR/${REV//\//_}"
mkdir -p "$OUT_DIR"

TMP="$(mktemp -d "${TMPDIR:-/tmp}/spinext-build-rev.XXXXXX")"
WT="$TMP/wt"
cleanup() {
    if [ -e "$WT" ]; then
        git -C "$ROOT" worktree remove --force "$WT" >/dev/null 2>&1 || true
    fi
    rm -rf "$TMP"
    git -C "$ROOT" worktree prune >/dev/null 2>&1 || true
}
trap cleanup EXIT

git -C "$ROOT" worktree add --quiet --detach "$WT" "$SHA"

SPINEXT_TIMING_COMMIT="$SHA" cargo build --offline --release \
    --manifest-path "$WT/Cargo.toml" \
    --target-dir "$OUT_DIR/build" \
    -p spinext-timing --bin spinext-timing

cp "$OUT_DIR/build/release/spinext-timing" "$OUT.tmp"
mv -f "$OUT.tmp" "$OUT"
echo "build-rev: $REV ($SHA) -> $OUT"
