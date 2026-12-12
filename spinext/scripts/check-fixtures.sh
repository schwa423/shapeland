#!/usr/bin/env bash
# Copyright 2026 the Shapeland Authors
# SPDX-License-Identifier: Apache-2.0 OR MIT
#
# Regenerates the conformance fixtures of spinext-testkit from the Python
# prototype (spinext/spec-check/gen_fixtures.py), in place, and fails if
# the result is not byte-identical to the committed files, printing which
# files differ. It refuses to run when the fixtures directory has
# uncommitted changes, so it never overwrites a hand edit. It deletes the
# directory's JSON files before regenerating, so a committed file the
# generator no longer writes shows as a deletion. If the generator itself
# fails, the fixtures are restored from HEAD and the script exits 1. On a
# difference the regenerated files are left in the working tree for
# inspection.

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
FIXTURES=spinext/crates/spinext-testkit/fixtures

if [ -n "$(git -C "$ROOT" status --porcelain -- "$FIXTURES")" ]; then
    echo "check-fixtures: $FIXTURES has uncommitted changes; commit or restore them first:" >&2
    git -C "$ROOT" status --short -- "$FIXTURES" >&2
    exit 1
fi

rm -f "$ROOT/$FIXTURES"/*.json
if ! python3 "$ROOT/spinext/spec-check/gen_fixtures.py"; then
    rm -f "$ROOT/$FIXTURES"/*.json
    git -C "$ROOT" checkout HEAD -- "$FIXTURES"
    echo "check-fixtures: the generator failed; fixtures restored from HEAD" >&2
    exit 1
fi

status=0
if ! git -C "$ROOT" diff --no-ext-diff --quiet HEAD -- "$FIXTURES"; then
    echo "check-fixtures: regenerated fixtures differ from the committed ones:" >&2
    git -C "$ROOT" --no-pager diff --no-ext-diff --stat HEAD -- "$FIXTURES" >&2
    status=1
fi
untracked="$(git -C "$ROOT" ls-files --others --exclude-standard -- "$FIXTURES")"
if [ -n "$untracked" ]; then
    echo "check-fixtures: the generator wrote files that are not committed:" >&2
    echo "$untracked" >&2
    status=1
fi
if [ "$status" -eq 0 ]; then
    echo "check-fixtures: fixtures match the prototype"
fi
exit "$status"
