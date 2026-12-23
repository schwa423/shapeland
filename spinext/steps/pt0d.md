# pt0d: design/023's untimed correctness step for the per-tile path (builder)

Design: `design/023-spinext-per-tile.md`, the Steps table's row pt0d,
sections 3, 4 and 6. Branch `spinext-pt0`, never merged, on pt0a's
commit; `spinext/steps/pt0a.md`'s rules hold.

Build what the row needs and pt0a left out: open fills (their cover
past the box), frames of more candidates than one pass takes, tile
sizes as the fixtures need them. Then check, against `cpu` under
today's rule: the corpus, `frame.json`, `frame-clip.json`, even-odd and
open fills, whole and damaged frames, retained and rebuilt.

- **Error bits**: a tile with over 2,048 keys, and a crowded slot, each
  set theirs, write nothing past a buffer, and leave the next frame
  right. Both cases are small scenes of your own.
- **The record bound**, reported a fill: the largest share of it used,
  and by which kind of shape.
- **The slot word keeps bits for a page** (Q6, D-112), with 0 pixels
  changed; say what it leaves for the block index.
- **Bytes, by calculation**, Tiger and Paris at both sizes, for the
  rasters pt0a's blocks hold and for a zoom frame's peak (old and new
  rasters at once), beside the present pool's content and capacity:
  (1) by content; (2) by each box's tiles; (3) by boxes cut to the
  guard rectangle; (4) by boxes cut to the surface, with what a pan
  would then have to make; (5) any bound you find that the CPU knows
  before the frame, tighter than (3). State design prediction 6
  against each, without a verdict. pt0a measured 125 and 505 MB by
  boxes on Paris where the design has 47 and 163: the design counted
  slots on the surface only.

If a kernel that pt0a timed changes, say which and why: pt0a is then
timed again.

## Must pass

0 pixels differ everywhere above; hashes equal over three runs;
`spinext/scripts/check.sh fast OUT spinext-metal spinext-timing` every
stage 0. A fixture the path cannot draw is a finding, reported, not
skipped in silence.

## Report

As pt0a's, with the table of bytes, the record bound's figures, and
what pt0b needs.
