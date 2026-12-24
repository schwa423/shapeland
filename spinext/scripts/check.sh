#!/bin/zsh
# Copyright 2026 the Shapeland Authors
# SPDX-License-Identifier: Apache-2.0 OR MIT
#
# Usage: spinext/scripts/check.sh TIER OUT_DIR [CRATE...]
#
# Runs the checks of a Spinext step in the worktree this script is in and
# writes one log per stage and a `status` file (one "stage exit-code" line
# per stage, then "end HH:MM:SS") into OUT_DIR. Run it in the background:
# the full tier takes about a quarter of an hour.
#
# TIER is one of:
#
#   fast  for the work inside a step. The crates named (at least one):
#         fmt, clippy and android clippy of them, then their tests. The
#         tests of a GPU crate (spinext-effects, spinext-metal,
#         spinext-retain, spinext-sort, spinext-timing) run once, with Metal required, under the lock.
#         Three things are left to the full tier: the 200-repeat soak
#         (gpu_render's two_hundred_under_api_validation_in_release);
#         gpu_compare's compare_against_itself_with_busy_loop, which
#         compares two timings of 2 runs a side and fails when another
#         job compiles beside it (when it is a full tier's only failure,
#         rerun it alone on a quiet machine before deciding); and,
#         when FEATURES is set, spinext-timing's tests in the default
#         build (they run with the features only; TIMING_DEFAULT=1 runs
#         both, for a step with tests that exist only without a feature).
#
#   full  before a commit lands on `spinext` and before a merge. The
#         whole workspace: fmt, clippy, android clippy of the crates named
#         (default: every Spinext crate that builds for android), every
#         test once. The GPU crates' tests run with Metal required, under
#         the lock; the other crates' tests run without it.
#         When spinext-metal differs from CHECKED_BASE, its tests run once
#         more, optimized but with debug assertions and overflow checks on
#         (stage gpu-checked; D-123). The 200-repeat soak, which refuses
#         debug assertions, is left out of that run.
#
# Environment:
#   FEATURES=baselines   also clippy and test spinext-timing with that
#                        feature (Metal required, under the lock)
#   IGNORED="..."        cargo test arguments for an extra run with
#                        `-- --ignored` (a test step's not-yet-built tests)
#   TESTS="..."          fast tier only: extra cargo test arguments that
#                        narrow the tests, e.g. "--test flat_layer"; they
#                        narrow the FEATURES run too
#   TIMING_DEFAULT=1     fast tier with FEATURES: see above
#   GPU_LOCK=DIR         the lock directory shared by every job that uses
#                        the GPU or times anything (required)
#   CHECKED_BASE=REV     what spinext-metal is compared with to decide on
#                        the gpu-checked stage (default origin/spinext)
#   SPINEXT_CORPUS, SPINEXT_BENCH_SCENES: default to this worktree's
#                        spinext/corpus and target/bench-scenes
#
# Every test runs once per tier. A GPU crate's tests that skip themselves
# without Metal are not run in that skipping form here; CI, which has no
# Metal, runs them so.

set -u
if [[ $# -lt 2 || ( $1 != fast && $1 != full ) ]]; then
    echo "usage: $0 fast|full OUT_DIR [CRATE...]" >&2
    exit 2
fi
TIER=$1
D=${2:a}
shift 2
if [[ -z "${GPU_LOCK:-}" ]]; then
    echo "check: GPU_LOCK is not set" >&2
    exit 2
fi
ROOT=${0:a:h:h:h}
cd $ROOT || exit 1
mkdir -p $D
export SPINEXT_CORPUS=${SPINEXT_CORPUS:-$ROOT/spinext/corpus}
export SPINEXT_BENCH_SCENES=${SPINEXT_BENCH_SCENES:-$ROOT/target/bench-scenes}
# A side worktree has neither directory (both are fetched, not tracked):
# tests that walk them would find nothing and fail. Refuse instead.
for d in $SPINEXT_CORPUS $SPINEXT_BENCH_SCENES; do
    if [[ ! -d $d ]]; then
        echo "check: $d does not exist; set SPINEXT_CORPUS and SPINEXT_BENCH_SCENES to the main worktree's" >&2
        exit 2
    fi
done

GPU_CRATES=(spinext-effects spinext-metal spinext-retain spinext-sort spinext-timing)
ANDROID_DEFAULT=(spinext-core spinext-cpu spinext-simd spinext-effects spinext-metal spinext-retain spinext-timing spinext-trace)
NAMED=($@)
if [[ $TIER == fast && ${#NAMED} -eq 0 ]]; then
    echo "check: the fast tier needs at least one crate" >&2
    exit 2
fi

: > $D/status
step() { name=$1; shift; "$@" > $D/$name.log 2>&1; echo "$name $?" >> $D/status; }
locked() {
    until mkdir $GPU_LOCK 2>/dev/null; do sleep 0.5; done
    "$@"
    rmdir $GPU_LOCK
}
metal() { SPINEXT_REQUIRE_METAL=1 "$@"; }
# Outside the lock no test may reach the GPU, whatever the caller's setting.
no_metal() { env -u SPINEXT_REQUIRE_METAL "$@"; }
# Optimized code with the checks of a debug build (D-123).
checked() { CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS=true "$@"; }
# Whether the renderer crate differs from what is on $CHECKED_BASE, in a
# commit or in the working tree. A base git does not know counts as changed.
renderer_changed() {
    ! git --no-pager diff --no-ext-diff --quiet ${CHECKED_BASE:-origin/spinext} -- spinext/crates/spinext-metal 2>/dev/null ||
        [[ -n "$(git status --porcelain -- spinext/crates/spinext-metal)" ]]
}
pkgs() { for c in $@; do print -n -- "-p $c "; done; }

step fmt cargo fmt --check

if [[ $TIER == fast ]]; then
    FAST_SKIP=(--skip two_hundred_under_api_validation_in_release --skip compare_against_itself_with_busy_loop)
    CPU=(); GPU=()
    for c in $NAMED; do
        if (( ${GPU_CRATES[(Ie)$c]} )); then GPU+=($c); else CPU+=($c); fi
    done
    step clippy cargo clippy --offline $(pkgs $NAMED) --all-targets -- -D warnings
    step android cargo clippy --offline --target aarch64-linux-android $(pkgs $NAMED) --all-targets -- -D warnings
    if (( ${#CPU} )); then
        step test no_metal cargo test --offline --release $(pkgs $CPU) ${=TESTS:-} --no-fail-fast
    fi
    if [[ -n "${FEATURES:-}" && -z "${TIMING_DEFAULT:-}" ]]; then
        GPU=(${GPU:#spinext-timing})
    fi
    if (( ${#GPU} )); then
        locked step gpu metal cargo test --offline --release $(pkgs $GPU) ${=TESTS:-} --no-fail-fast -- $FAST_SKIP
    fi
else
    ANDROID=(${NAMED:-$ANDROID_DEFAULT})
    step clippy cargo clippy --offline --workspace --all-targets -- -D warnings
    step android cargo clippy --offline --target aarch64-linux-android $(pkgs $ANDROID) --all-targets -- -D warnings
    EXCLUDE=(); for c in $GPU_CRATES; do EXCLUDE+=(--exclude $c); done
    step test no_metal cargo test --offline --release --workspace $EXCLUDE --no-fail-fast
    locked step gpu metal cargo test --offline --release $(pkgs $GPU_CRATES) --no-fail-fast
    if renderer_changed; then
        step build-checked checked cargo test --offline --release -p spinext-metal --no-run
        locked step gpu-checked metal checked cargo test --offline --release -p spinext-metal --no-fail-fast -- --skip two_hundred_under_api_validation_in_release
    else
        echo "gpu-checked not-needed" >> $D/status
    fi
fi

if [[ -n "${FEATURES:-}" ]]; then
    step clippy-features cargo clippy --offline -p spinext-timing --features $FEATURES --all-targets -- -D warnings
    FTESTS=(); FSKIP=()
    if [[ $TIER == fast ]]; then FTESTS=(${=TESTS:-}); FSKIP=(-- --skip compare_against_itself_with_busy_loop); fi
    locked step test-features metal cargo test --offline --release -p spinext-timing --features $FEATURES $FTESTS --no-fail-fast $FSKIP
fi
if [[ -n "${IGNORED:-}" ]]; then
    locked step ignored metal cargo test --offline --release ${=IGNORED} --no-fail-fast -- --ignored
fi
date "+end %H:%M:%S" >> $D/status
