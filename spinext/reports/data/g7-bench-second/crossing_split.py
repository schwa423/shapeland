# The crossing block's two frames apart: its frames alternate views A and
# B, and the two cost differently, so the block's median is one of the two.
# Usage: python3 -I crossing_split.py RUN_DIR
# Per run, the samples of each parity give a median; the lower is the
# cheaper frame of the cycle, the higher the dearer. Printed: medians over
# the runs, and the median per-run ratio to that run's `bench` zoom frame.
import sys, os, statistics, collections
root = sys.argv[1]
cross = collections.defaultdict(lambda: [[], []])  # (unit, side, run) -> parity lists
zoom = collections.defaultdict(list)
for side in ("a", "b"):
    with open(os.path.join(root, side, "samples.tsv"), encoding="utf-8") as f:
        head = None
        for line in f:
            if line.startswith("#"):
                continue
            p = line.rstrip("\n").split("\t")
            if head is None:
                head = p
                ir, ib, iw, iv, js = (head.index(k) for k in ("run", "block", "row", "value_us", "sample"))
                continue
            if p[iw] != "frame_wall" or not p[ib].endswith("no markers"):
                continue
            g, u, k = p[ib].split(";")[0].split("/")[:3]
            if g == "bench-second" and k == "crossing":
                cross[(u, side, p[ir])][int(p[js]) % 2].append(float(p[iv]))
            elif g == "bench" and k == "zoom":
                zoom[(u, side, p[ir])].append(float(p[iv]))
print("unit\tcheaper_us\tdearer_us\tcheaper_over_first_zoom\tdearer_over_first_zoom\truns")
for u in sorted({k[0] for k in cross}):
    lo, hi, rlo, rhi = [], [], [], []
    for key, (e, o) in cross.items():
        if key[0] != u:
            continue
        a, b = sorted((statistics.median(e), statistics.median(o)))
        z = statistics.median(zoom[key])
        lo.append(a); hi.append(b); rlo.append(a / z); rhi.append(b / z)
    m = statistics.median
    print(f"{u}\t{m(lo):.0f}\t{m(hi):.0f}\t{m(rlo):.3f}\t{m(rhi):.3f}\t{len(lo)}")
