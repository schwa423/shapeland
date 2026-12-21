# Within-binary ratios of the demo's blocks under the second preparation
# over the first, from per-run medians.
# Usage: python3 -I pair_ratio.py RUN_DIR   (groups bench and bench-second)
# RUN_DIR holds a/ and b/ with samples.tsv; both sides are one binary, so
# their runs are pooled. Only the "no markers" blocks are read.
import sys, os, random, statistics, collections
root = sys.argv[1]
ROWS = ("frame_wall", "frame_cpu", "gpu_cb_plain", "prepare_wall")
med = collections.defaultdict(dict)  # (group, unit, kind, row) -> {(side, run): median}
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
            if p[iw] not in ROWS or not p[ib].endswith("no markers"):
                continue
            g, u, k = p[ib].split(";")[0].split("/")[:3]
            vals[(g, u, k, p[iw], p[ir])].append(float(p[iv]))
    for (g, u, k, row, run), v in vals.items():
        med[(g, u, k, row)][(side, run)] = statistics.median(v)

def boot(xs, n=10000, seed=1):
    r = random.Random(seed)
    k = len(xs)
    out = sorted(statistics.median([xs[r.randrange(k)] for _ in range(k)]) for _ in range(n))
    return out[int(0.025 * n)], out[int(0.975 * n)]

units = sorted({(u, k) for (g, u, k, _) in med if g == "bench-second"})
print("unit\tkind\trow\tfirst_us\tsecond_us\tratio\tlo\thi\truns")
for u, k in units:
    for row in ROWS:
        s = med.get(("bench-second", u, k, row))
        if not s:
            continue
        f = med.get(("bench", u, k, row))
        sm = statistics.median(s.values())
        if not f:
            print(f"{u}\t{k}\t{row}\t-\t{sm:.0f}\t-\t-\t-\t{len(s)}")
            continue
        keys = sorted(set(s) & set(f))
        ratios = [s[x] / f[x] for x in keys if f[x] > 0]
        if not ratios:
            continue
        lo, hi = boot(ratios)
        print(f"{u}\t{k}\t{row}\t{statistics.median(f.values()):.0f}\t{sm:.0f}\t"
              f"{statistics.median(ratios):.3f}\t{lo:.3f}\t{hi:.3f}\t{len(ratios)}")
