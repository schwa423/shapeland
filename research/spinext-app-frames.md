# Charter: what bounds the frames that applications draw

**Question.** Most of our optimizing follows two drawings, Paris and Tiger.
Recent studies show that their largest remaining gain (a moving scene kept as
one list) does little for scrolling text, windows and games. What bounds
*those* frames today, and what would shorten them most?

**The frames:** a page of text scrolled by whole and by fractional pixels,
glyph by glyph; windows moved over windows; the side-scroller "meadow" at
1920 x 1080 and 3840 x 2160; cards with shadows and a blur; each back to back
and, where measured, paced at 60 and 120 Hz.

**To find out**

1. For each frame, from data already in the repository: the frame's length,
   the CPU's share, the GPU's share by stage, waiting. What is missing, and the
   smallest run that would supply it.
2. What bounds each: pixels, layers over one pixel, tiles, dispatches, items,
   CPU work per item, or the time between dispatches.
3. The three to five changes that would shorten them most, with an expected
   size in ms from measured rates. For each: does design/023 (per tile),
   design/031, 033, the retained list or `research/spinext-fewer-dispatches.md`
   already cover it?
4. The same frames in compute Vello or another renderer, where our own
   measurements hold them; otherwise say that we do not know.
5. On a phone: which of these would bind first with less memory bandwidth
   (`research/spinext-vulkan-feasibility-findings.md`).

**Method.** Reading this repository's code, reports and run tables. No builds,
no GPU. Findings: `research/spinext-app-frames-findings.md`, claims marked
measured, read, inferred or guessed.
