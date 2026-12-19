# Ratio of run medians, place over prepare-alt (and flatten), per scene and row.
# Usage: python3 -I ratio.py RUN_DIR   (RUN_DIR holds a/ and b/ with samples.tsv)
import sys, os, random, statistics, collections
root = sys.argv[1]
med = collections.defaultdict(dict)  # (unit, scene, row) -> {(side, run): median}
for side in ("a", "b"):
    vals = collections.defaultdict(list)
    with open(os.path.join(root, side, "samples.tsv"), encoding="utf-8") as f:
        head = None
        for line in f:
            if line.startswith("#"):
                continue
            p = line.rstrip("\n").split("\t")
            if head is None:
                head = p
                ir, ib, iw, iv = (head.index(k) for k in ("run", "block", "row", "value_us"))
                continue
            if p[iw].startswith("probe"):
                continue
            unit, scene = p[ib].split("/")[:2]
            vals[(unit, scene, p[iw], p[ir])].append(float(p[iv]))
    for (unit, scene, row, run), v in vals.items():
        med[(unit, scene, row)][(side, run)] = statistics.median(v)

def boot(xs, f=statistics.median, n=10000, seed=1):
    r = random.Random(seed)
    k = len(xs)
    out = sorted(f([xs[r.randrange(k)] for _ in range(k)]) for _ in range(n))
    return out[int(0.025 * n)], out[int(0.975 * n)]

for row in ("prepare_wall", "prepare_cpu"):
    print(row)
    for scene in ("glyph", "line", "paragraph"):
        pl, pa, fl = (med[(u, scene, row)] for u in ("place", "prepare-alt", "flatten"))
        keys = sorted(set(pl) & set(pa))
        mp = statistics.median(pl[k] for k in keys)
        ma = statistics.median(pa[k] for k in keys)
        mf = statistics.median(fl.values())
        ratios = [pl[k] / pa[k] for k in keys]
        lo, hi = boot(ratios)
        print(f"  {scene:9s} runs {len(keys)}  place {mp:9.2f}  prepare-alt {ma:9.2f}  flatten {mf:9.2f}"
              f"  place/prepare-alt {mp/ma:.4f}  per-run median {statistics.median(ratios):.4f}"
              f" [{lo:.4f}, {hi:.4f}]  min {min(ratios):.4f} max {max(ratios):.4f}")
