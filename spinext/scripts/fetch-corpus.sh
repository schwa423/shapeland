#!/usr/bin/env bash
# Copyright 2026 the Shapeland Authors
# SPDX-License-Identifier: Apache-2.0 OR MIT
#
# Fetches resvg's SVG test suite at a pinned commit into spinext/corpus/resvg
# (gitignored). Does nothing if that commit is already checked out there.
# The usvg and resvg crate versions in the root Cargo.toml match this commit.

set -euo pipefail

REPO=https://github.com/linebender/resvg
SHA=090a172c3ac7af03e4f9411787bb373ea5a3a3f2

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
DEST="$ROOT/spinext/corpus/resvg"

if [ -d "$DEST/.git" ] && [ "$(git -C "$DEST" rev-parse HEAD 2>/dev/null)" = "$SHA" ]; then
    echo "resvg corpus already at $SHA"
    exit 0
fi

rm -rf "$DEST"
mkdir -p "$DEST"
git -C "$DEST" init -q
git -C "$DEST" remote add origin "$REPO"
git -C "$DEST" fetch -q --depth 1 origin "$SHA"
git -C "$DEST" checkout -q FETCH_HEAD
echo "resvg corpus fetched at $SHA into $DEST"
