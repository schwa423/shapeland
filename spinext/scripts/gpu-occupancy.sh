#!/usr/bin/env bash
# Copyright 2026 the Shapeland Authors
# SPDX-License-Identifier: Apache-2.0 OR MIT

set -euo pipefail

usage() {
    cat <<'EOF'
usage: spinext/scripts/gpu-occupancy.sh --scratch DIR [options] -- PROGRAM [ARG...]

Says how full the GPU was while PROGRAM's compute work ran on it. Runs
PROGRAM once under Apple's `xctrace` (Xcode is needed) and prints, for each
kind of command buffer and for each encoder in it: how many there were,
their GPU time, the mean of Apple's counter "Compute Occupancy" and the
number of samples. The counter is the share of the SIMD groups the GPU can
hold at once that were running.

  --scratch DIR   where the recording goes while it is read. Inside a git
                  work tree only if git ignores it.
  --seconds S     seconds recorded (default 1). PROGRAM is stopped at the
                  end if it still runs.
  --skip S        let PROGRAM run S seconds first and keep only what comes
                  after them (default 0): for one that starts slowly.
  --env NAME=V    set a variable for PROGRAM; may be given several times. It
                  does not see all of the caller's.
  --each          also list every command buffer, in order of start.
  --lock DIR      hold this lock directory while PROGRAM runs: wait until it
                  can be made, remove it after. Not held while reading.
  --keep          leave the recording in the scratch directory and say where.
  --help          this text.

What it records: everything Apple's template "Metal System Trace" with the
instrument "Metal GPU Counters" does. That includes the GPU work and the
names of every process on the machine during the recording.
What it keeps: this table. Rows of other processes are only counted; their
names are never printed.
What it deletes: the recording and all that was exported from it, also when
something fails, and the raw copy that xctrace leaves in the user's temporary
folder. With --keep the recording stays: it holds
other processes' names, so do not share or commit it, and delete it when done.

What it can tell apart: command buffers, and the encoders in one. Those
without a label are called "Command Buffer 0", "Compute Command 0" and so on,
by their order; buffers with the same encoders are counted together, so
label them or use --each. "GPU Execution" is work submitted before the kept
part began.
What it cannot: the dispatches inside one encoder, which the GPU reports as
one interval. Apple's shader timeline only notes now and then which kernels
it meets, and that does not line up with the counter. A program that wants
its stages apart must give each an encoder.

Samples come in bursts of four about every 130 us, sometimes closer: one
short command buffer says little, many of the same kind say much. Now and
then they stop well before the end; what they do not cover is left out.
The counter is the whole GPU's: compute work of other processes at the same
time is in it, and the last line says how much of the time that was.

Recording slows PROGRAM. The GPU times say how the samples were spread and
are not timings. PROGRAM should open no window. Its output is discarded,
its errors too: if it fails, run it alone.
SPINEXT_REQUIRE_METAL=1 is set for it.

Reading takes longer than recording, up to a minute for each second kept:
Apple's exporter writes all 31 counters and cannot be asked for one.
EOF
}

fail() {
    echo "gpu-occupancy: $*" >&2
    exit 1
}
wrong() {
    echo "gpu-occupancy: $* (--help says more)" >&2
    exit 2
}

SCRATCH='' SECONDS_KEPT=1 SKIP=0 LOCK='' KEEP='' EACH=() VARS=()
while [ "$#" -gt 0 ]; do
    case "$1" in
    --help | -h) usage && exit 0 ;;
    --each) EACH=(--each) && shift ;;
    --keep) KEEP=1 && shift ;;
    --scratch | --seconds | --skip | --lock | --env)
        [ "$#" -ge 2 ] || wrong "$1 needs a value"
        case "$1" in
        --scratch) SCRATCH=$2 ;;
        --seconds) SECONDS_KEPT=$2 ;;
        --skip) SKIP=$2 ;;
        --lock) LOCK=$2 ;;
        --env)
            [[ "$2" =~ ^[A-Za-z_][A-Za-z0-9_]*= ]] || wrong "--env: not NAME=VALUE"
            VARS+=(--env "$2")
            ;;
        esac
        shift 2
        ;;
    --) shift && break ;;
    *) wrong "unknown option $1" ;;
    esac
done
[ -n "$SCRATCH" ] || wrong "--scratch DIR is required"
[ "$#" -ge 1 ] || wrong "no program given after --"
ms() {
    [[ "$1" =~ ^[0-9]{1,3}(\.[0-9]{1,3})?$ ]] || return 1
    awk -v s="$1" 'BEGIN { printf "%d", s * 1000 + 0.5 }'
}
KEPT_MS=$(ms "$SECONDS_KEPT") && [ "$KEPT_MS" -gt 0 ] || wrong "--seconds: $SECONDS_KEPT"
SKIP_MS=$(ms "$SKIP") || wrong "--skip: $SKIP"
PROGRAM=$(command -v -- "$1") && [ -f "$PROGRAM" ] && [ -x "$PROGRAM" ] || wrong "not a program: $1"
PROGRAM="$(cd "$(dirname "$PROGRAM")" && pwd)/$(basename "$PROGRAM")"
shift
xcrun --find xctrace >/dev/null 2>&1 || fail "xctrace is not installed (it comes with Xcode)"

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
umask 077
mkdir -p "$SCRATCH"
SCRATCH="$(cd "$SCRATCH" && pwd)"
TMP="$(mktemp -d "$SCRATCH/gpu-occupancy.XXXXXX")"
LOCKED=''
RECORDING=''
# xctrace leaves a raw copy of every recording in the user's temporary folder,
# whatever TMPDIR says. The one that is new since the start is this run's; if
# there are several, someone else records too and nothing is deleted.
RAW="$(getconf DARWIN_USER_TEMP_DIR)"
raw_copies() {
    find "$RAW" -maxdepth 1 -type f -name 'instruments*.ktrace' 2>/dev/null | sort
}
delete_raw_copy() {
    [ -n "$RECORDING" ] || return 0
    RECORDING=''
    local new
    new="$(raw_copies | comm -13 "$TMP/before" -)"
    if [ -z "$new" ]; then
        return 0
    elif [ "$(wc -l <<<"$new")" -eq 1 ] && ! lsof -- "$new" >/dev/null 2>&1; then
        rm -f -- "$new"
    else
        echo "gpu-occupancy: left in $RAW, not known to be this run's: new instruments*.ktrace" >&2
    fi
}
cleanup() {
    delete_raw_copy
    if [ -n "$LOCKED" ]; then rmdir "$LOCK" || true; fi
    if [ -n "$KEEP" ] && [ -d "$TMP/run.trace" ]; then
        find "$TMP" -mindepth 1 -maxdepth 1 ! -name run.trace -exec rm -rf {} +
        echo "kept, with other processes' names in it: $TMP/run.trace" >&2
    else
        rm -rf "$TMP"
    fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
if git -C "$TMP" rev-parse --is-inside-work-tree >/dev/null 2>&1 &&
    ! git -C "$TMP" check-ignore -q "$TMP"; then
    fail "the scratch directory is in a git work tree and not ignored"
fi

WINDOW=()
[ "$SKIP_MS" -eq 0 ] || WINDOW=(--window "${KEPT_MS}ms")
if [ -n "$LOCK" ]; then
    until mkdir "$LOCK" 2>/dev/null; do
        [ -d "$LOCK" ] || fail "cannot make the lock directory $LOCK"
        sleep 5
    done
    LOCKED=1
fi
STATUS=0
# xctrace's own status is not 0 when it stops the program at the limit, so
# the recording itself is looked at below.
raw_copies >"$TMP/before"
RECORDING=1
xcrun xctrace record --template 'Metal System Trace' --instrument 'Metal GPU Counters' \
    --output "$TMP/run.trace" --time-limit "$((SKIP_MS + KEPT_MS))ms" ${WINDOW[@]+"${WINDOW[@]}"} \
    --env SPINEXT_REQUIRE_METAL=1 ${VARS[@]+"${VARS[@]}"} --target-stdout /dev/null \
    --launch -- "$PROGRAM" "$@" </dev/null >/dev/null 2>&1 || STATUS=$?
delete_raw_copy
if [ -n "$LOCKED" ]; then
    LOCKED=''
    rmdir "$LOCK"
fi
[ -d "$TMP/run.trace" ] || fail "xctrace made no recording (status $STATUS)"
echo "recorded: $(du -sm "$TMP/run.trace" | cut -f1) MB; reading it takes a while" >&2

# What xctrace says is not passed on: it could quote the recording.
export_to() {
    xcrun xctrace export --input "$TMP/run.trace" "${@:2}" --output "$1" >/dev/null 2>&1 ||
        fail "xctrace could not export the recording"
}
table() {
    echo "/trace-toc/run[@number=\"1\"]/data/table[@schema=\"$1\"]"
}
export_to "$TMP/toc.xml" --toc
export_to "$TMP/info.xml" --xpath "$(table gpu-counter-info)"
export_to "$TMP/intervals.xml" --xpath "$(table metal-gpu-intervals)"
# The counters are hundreds of megabytes: read from a pipe, never stored.
xcrun xctrace export --input "$TMP/run.trace" --xpath "$(table gpu-counter-value)" 2>/dev/null |
    python3 -I "$HERE/gpu_occupancy.py" --toc "$TMP/toc.xml" --info "$TMP/info.xml" \
        --intervals "$TMP/intervals.xml" --counters - ${EACH[@]+"${EACH[@]}"}
