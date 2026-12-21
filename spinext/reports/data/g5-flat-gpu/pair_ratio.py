# Within-binary ratios of paired blocks, from per-run medians.
# Usage: python3 -I pair_ratio.py RUN_DIR   (group flat-frame-gpu)
# RUN_DIR holds a/ and b/ with samples.tsv; both sides are one binary, so
# their runs are pooled.
import sys, os, random, statistics, collections
root = sys.argv[1]
med = collections.defaultdict(dict)  # (block, row) -> {(side, run): median}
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
            vals[("/".join(p[ib].split(";")[0].split("/")[:2]), p[iw], p[ir])].append(float(p[iv]))
    for (block, row, run), v in vals.items():
        med[(block, row)][(side, run)] = statistics.median(v)

def boot(xs, n=10000, seed=1):
    r = random.Random(seed)
    k = len(xs)
    out = sorted(statistics.median([xs[r.randrange(k)] for _ in range(k)]) for _ in range(n))
    return out[int(0.025 * n)], out[int(0.975 * n)]

def pair(label, num, den, row):
    a, b = med.get((num, row), {}), med.get((den, row), {})
    keys = sorted(set(a) & set(b))
    if not keys:
        return
    ratios = [a[k] / b[k] for k in keys]
    lo, hi = boot(ratios)
    ma, mb = statistics.median(a[k] for k in keys), statistics.median(b[k] for k in keys)
    print(f"  {label:34s} {row:14s} runs {len(keys):2d}  {mb:10.1f} -> {ma:10.1f}"
          f"  ratio {statistics.median(ratios):.4f} [{lo:.4f}, {hi:.4f}]  diff {ma - mb:+9.1f} us")

scenes = sorted({k[0].split("/", 1)[1] for k in med})
for row in ("frame_wall", "frame_cpu", "prepare_wall", "rasterize_wall", "render_wall",
            "wait_wall", "release_wall", "gpu_cb_plain"):
    print(row)
    for s in scenes:
        pair(s + " gpuflat/prepare", "frame-gpuflat-metal/" + s, "frame-prepare-metal/" + s, row)
        pair(s + " gpuflat/flat", "frame-gpuflat-metal/" + s, "frame-flat-metal/" + s, row)
        pair(s + " flat/prepare", "frame-flat-metal/" + s, "frame-prepare-metal/" + s, row)
