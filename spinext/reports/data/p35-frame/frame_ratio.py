# Whole-frame rows, frame-flat over frame-prepare, per scene, renderer and row.
# Usage: python3 -I frame_ratio.py RUN_DIR   (RUN_DIR holds a/ and b/ with samples.tsv)
import sys, os, random, statistics, collections
root = sys.argv[1]
med = collections.defaultdict(dict)  # (unit, scene, engine, row) -> {(side, run): median}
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
            unit, scene, rest = p[ib].split("/", 2)
            engine = rest.split(";")[0]
            vals[(unit, scene, engine, p[iw], p[ir])].append(float(p[iv]))
    for (unit, scene, engine, row, run), v in vals.items():
        med[(unit, scene, engine, row)][(side, run)] = statistics.median(v)

def boot(xs, n=10000, seed=1):
    r = random.Random(seed)
    k = len(xs)
    out = sorted(statistics.median([xs[r.randrange(k)] for _ in range(k)]) for _ in range(n))
    return out[int(0.025 * n)], out[int(0.975 * n)]

engines = sorted({k[2] for k in med})
for row in ("frame_wall", "frame_cpu", "prepare_wall", "rasterize_wall", "render_wall", "release_wall"):
    print(row)
    for scene in ("glyph", "line", "paragraph"):
        for e in engines:
            fl, pr = med[("frame-flat", scene, e, row)], med[("frame-prepare", scene, e, row)]
            keys = sorted(set(fl) & set(pr))
            if not keys:
                continue
            mf = statistics.median(fl[k] for k in keys)
            mp = statistics.median(pr[k] for k in keys)
            ratios = [fl[k] / pr[k] for k in keys]
            lo, hi = boot(ratios)
            print(f"  {scene:9s} {e:22s} runs {len(keys)}  prepare {mp:10.1f}  flat {mf:10.1f}"
                  f"  flat/prepare {statistics.median(ratios):.4f} [{lo:.4f}, {hi:.4f}]"
                  f"  diff {mf - mp:+9.1f} us")
