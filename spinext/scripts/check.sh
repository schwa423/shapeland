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
#         Two savings, D-191 (spinext/reports/test-reference.md):
#         spinext-sort's GPU suite (tests/metal.rs, 7 minutes) runs only
#         when something it depends on is not as it was when the suite last
#         passed on this machine: the crate, the root's Cargo.toml and
#         Cargo.lock, the compiler or the version of macOS, whose driver
#         compiles the kernels. The stage reads "sort-gpu not-needed"
#         otherwise; SORT_GPU=1 runs it all the same.
#         With FEATURES, spinext-timing's tests run once, with the
#         features; of the default build only the tests that the other
#         lacks run (stage default-only). A fault that shows only without
#         the features, in a test that both have, is not seen here.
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
#   SORT_GPU=1           full tier: run the sort's GPU suite in any case
#   GPU_LOCK=DIR         the lock directory shared by every job that uses
#                        the GPU or times anything (required)
#   CHECKED_BASE=REV     what spinext-metal is compared with to decide on
#                        the gpu-checked stage (default origin/spinext)
#   SPINEXT_CORPUS, SPINEXT_BENCH_SCENES: default to this worktree's
#                        spinext/corpus and target/bench-scenes
#
# Every test runs once per tier, but for the sort's GPU suite. A GPU crate's tests that skip themselves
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
# What the sort's GPU suite depends on, as one line. Files are hashed as they
# lie in the working tree, so an edit not committed counts.
sort_key() {
    {
        find spinext/crates/spinext-sort Cargo.toml Cargo.lock -type f -print0 | sort -z | xargs -0 shasum -a 256
        rustc -vV
        sw_vers
    } | shasum -a 256 | cut -d ' ' -f 1
}
# Shared by this machine's worktrees and never committed: it tells of this
# machine alone.
SORT_PASSED=$(git rev-parse --path-format=absolute --git-common-dir)/spinext-sort-gpu-passed
# The tests of a build of spinext-timing, as "binary name". cargo names a
# binary on stderr before the binary lists its tests; the hash of its file
# name, which differs between the builds, is left out.
timing_tests() {
    metal cargo test --offline --release -p spinext-timing $@ -- --list 2>&1 | awk '
        /^ *Running / { b = $2 == "unittests" ? $3 : $2 }
        /^ *Doc-tests / { b = "doc" }
        / *: test$/ { sub(/: test$/, ""); print b " " $0 }' | sort
}
# Runs the tests of the default build that the build with FEATURES lacks. A
# list that is empty means that listing failed, and is an error: nothing
# would run, and nobody would know.
default_only() {
    timing_tests > $D/tests-default.txt
    timing_tests --features $FEATURES > $D/tests-features.txt
    if [[ ! -s $D/tests-default.txt || ! -s $D/tests-features.txt ]]; then
        echo "no tests listed"
        return 1
    fi
    comm -23 $D/tests-default.txt $D/tests-features.txt > $D/tests-default-only.txt
    local names=(${(f)"$(cut -d ' ' -f 2- $D/tests-default-only.txt)"})
    echo "${#names} tests of the default build alone"
    (( ${#names} )) || return 0
    # A name that another binary has too runs there as well.
    metal cargo test --offline --release -p spinext-timing --no-fail-fast -- --exact $names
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
    # Taken out here and run apart below: the sort, and with FEATURES the
    # timing crate's default build.
    GPU=(${GPU_CRATES:#spinext-sort})
    if [[ -n "${FEATURES:-}" ]]; then GPU=(${GPU:#spinext-timing}); fi
    locked step gpu metal cargo test --offline --release $(pkgs $GPU) --no-fail-fast
    # The sort's other tests take seconds and need no GPU. Found by name, so
    # that a new file is run.
    SORT_CPU=(); for t in spinext/crates/spinext-sort/tests/*.rs; do
        [[ ${t:t:r} == metal ]] || SORT_CPU+=(--test ${t:t:r})
    done
    step sort no_metal cargo test --offline --release -p spinext-sort --lib --examples $SORT_CPU --no-fail-fast
    KEY=$(sort_key)
    if [[ -n "${SORT_GPU:-}" || "$(cat $SORT_PASSED 2>/dev/null)" != $KEY ]]; then
        locked step sort-gpu metal cargo test --offline --release -p spinext-sort --test metal --no-fail-fast
        # Only a pass is remembered.
        if grep -qx "sort-gpu 0" $D/status; then echo $KEY > $SORT_PASSED; fi
    else
        echo "sort-gpu not-needed" >> $D/status
    fi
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
    if [[ $TIER == full ]]; then locked step default-only default_only; fi
fi
if [[ -n "${IGNORED:-}" ]]; then
    locked step ignored metal cargo test --offline --release ${=IGNORED} --no-fail-fast -- --ignored
fi
date "+end %H:%M:%S" >> $D/status
