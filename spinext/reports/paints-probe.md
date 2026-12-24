# Speed probe for gradients and placed images (design/029, step p0)

Probe at `78840d50` on `probe-paint`, 16 runs, on a quiet machine on AC power,
2026-12-24 10:44 to 10:53. GPU time of the composite kernel alone. Table:
`data/paint-p0/table.txt`. The formal reading was fixed before the run; the
layered one was added after a first rough run, before the judged one.

**Formal reading, one opaque full-screen frame: within the limit of 1.5.** A
linear gradient costs 0.99 of a flat pixel at 1280 x 800 and 1.01 at 2048 x
2048, with 2 or 257 stops alike; radial the same (no limit set). An image
turned by 30 degrees costs what today's image form does; one shrunk to 2
texels a pixel 1.00 and 1.37 of it. Frames without paints cost what they do
in the image form: Paris 1.02 and 1.04 of the plain form (limit 1.05), Tiger
0.96, with the interval at 2048 reaching 1.01.

**Layered reading, 9 translucent full-screen layers against 1: over it.** This
takes out what the kernel spends a pixel in any case. A linear gradient layer
costs 2.5 to 2.7 of a flat layer, a radial one 2.9 to 3.0, a turned image 1.7
to 1.8 of an unturned one. In time: 0.071 ns a pixel against 0.027 at 2048 x
2048, so 0.19 ms more for each full-screen gradient layer there, and 0.05 ms
at 1280 x 800.

**Reading it.** On screen a gradient costs nothing visible until many
see-through ones lie on top of each other. If the flat path gets faster (the
covered-tiles probe), the full-screen ratio will move towards the layered one.
The layered images read the same texels again, so they leave out most of the
memory's cost.
