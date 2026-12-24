# Charter: storing coverage in fewer bytes

**Question** (from the owner, 2026-12-24; not urgent). The per-tile path of
design/023 keeps 256 bytes for each 16 x 16 tile that an edge crosses. Tiles
wholly covered or empty already cost a mark and no bytes. Can the edge tiles
be kept in much less, is that worth its cost, and how does our memory compare
with other renderers'?

**To find out**

1. What the 256 bytes hold: how many edge tiles are crossed by one straight
   edge, by two, by more; how many have whole rows or an 8 x 8 quarter empty or
   full; how many distinct values. What can be derived from existing data and
   code, and the smallest CPU-only count that supplies the rest.
2. Forms, each with bytes a tile, exactness, how the drawing stage reads one
   pixel at random, how the kernels that fill it write it, and what it does to
   the pool's allocation: an edge equation in place of bytes; quarters or rows
   with marks; fewer bits a pixel (what error); differences along a row; one
   value and a mask; 8 x 8 tiles; shared blocks for equal tiles.
3. Bandwidth as well as size: bytes read and written a frame, on the M1 Max and
   on a phone with far less bandwidth.
4. Other renderers, from their source: what compute Vello, Vello's CPU and
   sparse-strip forms, Skia Graphite and Impeller hold for the same content
   between frames and within one: atlases, scratch buffers, tile and segment
   lists, multisampled targets. Bytes for Tiger and Paris at 1280 x 800 and
   2048 x 2048 where they can be computed; which of our own Vello runs could
   report its buffer sizes.
5. Whether any form is worth a probe: expected MB and ms, the rule that would
   decide, and what it would delay.

**Method.** Reading and arithmetic; no builds or GPU at first. Findings:
`research/spinext-coverage-storage-findings.md`. Byte-exact forms are kept
apart from those that change pixels (OQ-62).
