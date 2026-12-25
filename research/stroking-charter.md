# Charter: a standard stroker of our own

Question (OQ-105): what should a high-quality, fast stroke-to-fill function for
Shapeland and Spinext look like? Josh, 2026-12-24 (D-163): stroking is standard
vector graphics, though not part of the renderer; dashes can wait; strokes of
varying width may matter later.

1. **What "right" means.** The covered shape of a stroke by SVG, PDF and the
   literature: joins, caps, cusps, tight curves (evolutes), closed paths,
   zero-length pieces, very wide strokes. Where the definitions differ.
2. **What others do**, from source: kurbo, Skia (path stroker and Graphite's
   GPU strokes), Vello's stroke expansion on the GPU, Impeller; the papers they
   rest on. For each: method for offset curves, error bound, overlaps left in
   the outline, edges made, known faults, licence.
3. **Our renderer's needs.** It sums winding over a pixel, so overlaps inside
   an edge pixel show (design/036). Edges are 1/32 px, lines only: can the
   stroker give lines directly at the zoom's tolerance, and skip a curve fit?
   What is kept across a zoom, a pan, a change of width?
4. **Cost.** Estimates per corner and per curve; where it runs (once at import,
   at each fresh zoom level, on lent threads, on the GPU). No measurement in
   this study; name the probes that would decide.
5. **Room for later**: varying width, a brush along a curve, hairlines,
   dashes. Which choices now would shut them out.

Out: findings in `research/stroking-findings.md` with a recommendation and the
questions for Josh, each with a pick. No code.
