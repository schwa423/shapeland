#!/bin/zsh
# pt0k.sh STEP...: the experiments of spinext/steps/pt0k.md, each GPU
# command alone under the lock. Logs in pt0k/logs.
K=SCRATCH/pt0k
GPU=$K/../pt0d/gpu.sh
export CARGO_TARGET_DIR=$K/target CARGO_BUILD_JOBS=3
export SPINEXT_BENCH_SCENES=WORKTREES/spinext/target/bench-scenes
X=$K/target/release/examples/pt0k
T=$K/target/release/spinext-timing
mkdir -p $K/logs; cd $K/tree || exit 9
# The ladder of one variant, smallest input first; stops at the first
# case that is not equal.
ladder() {
  for c in plain one row many tiger-1280x800 tiger-2048x2048; do
    zsh $GPU $K/logs/$1-$c$2.log $X gpu $1 $c; s=$?
    echo "$1 $c$2: exit $s"; [ $s = 0 ] || return $s
  done
}
# The block check (view drawn again), as first observed.
whole() {
  for u in tiger-1280x800 tiger-2048x2048; do for side in rule-i mulhi; do for st in --zoom-staged ""; do
    l=whole-$1-$u-$side$st; command rm -rf $K/logs/$l
    PT0K_VARIANT=$1 zsh $GPU $K/logs/$l.log $T run --blocks per-tile-zoom:$u --zoom-side $side $st --samples 1 --out $K/logs/$l
    s=$?; echo "$l: exit $s: $(grep -h stopped $K/logs/$l.log)"
    # Any failure but a differing view ends the step.
    [ $s = 0 ] || grep -q "drawn again differs" $K/logs/$l.log || return $s
  done; done; done
}
case $1 in
  build) cargo build --release --offline -p spinext-timing --bin spinext-timing --example pt0k > $K/logs/build.log 2>&1; s=$?; tail -3 $K/logs/build.log; exit $s;;
  e) for u in tiger-1280x800 tiger-2048x2048 paris-1280x800 paris-2048x2048; do $X e $u || exit; done | tee $K/logs/e.log;;
  ladder) ladder $2;;
  checked) export MTL_DEBUG_LAYER=1 MTL_SHADER_VALIDATION=1; ladder $2 -validated;;
  whole) whole $2;;
  *) echo "build | e | ladder VARIANT | checked VARIANT | whole VARIANT"; exit 9;;
esac
