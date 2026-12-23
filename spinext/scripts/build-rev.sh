#!/usr/bin/env bash
# Copyright 2026 the Shapeland Authors
# SPDX-License-Identifier: Apache-2.0 OR MIT
#
# Usage: [FEATURES=a,b] spinext/scripts/build-rev.sh REV
#
# Builds commit REV's `spinext-timing` (release, --offline) in a temporary
# detached git worktree and copies the binary to target/timing-bin/REV-c1
# (a `/` in REV becomes `_`). Every crate is built as one codegen unit
# (D-106): with several, code added anywhere in a crate can move what is
# inlined elsewhere in it, and a comparison then times that. `-c1` keeps
# these binaries apart from the earlier ones, built with cargo's default;
# the two kinds are not compared with each other. The commit is embedded
# in the binary through SPINEXT_TIMING_COMMIT. With FEATURES the build has
# those cargo features and the name gains them (REV-c1+a+b). The temporary
# worktree is removed afterwards, also when the build fails. The caller's worktree, index and stash are not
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
FEATURES="${FEATURES:-}"
OUT="$OUT_DIR/${REV//\//_}-c1${FEATURES:+"+${FEATURES//,/+}"}"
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

CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 SPINEXT_TIMING_COMMIT="$SHA" \
    cargo build --offline --release \
    --manifest-path "$WT/Cargo.toml" \
    --target-dir "$OUT_DIR/build-c1" \
    -p spinext-timing --bin spinext-timing ${FEATURES:+--features "$FEATURES"}

cp "$OUT_DIR/build-c1/release/spinext-timing" "$OUT.tmp"
mv -f "$OUT.tmp" "$OUT"
echo "build-rev: $REV ($SHA) -> $OUT"
