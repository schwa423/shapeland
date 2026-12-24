# Charter: dither and noise, the state of the art

**Question** (from the owner, 2026-12-24; for later use). When soft gradients,
shadows and blurs show bands, which dither or noise should Spinext use, and
what else in the effects work could use such noise?

**To find out**

1. The kinds: ordered (Bayer), white, blue noise (void and cluster), noise
   with a triangular distribution, interleaved gradient noise, spatiotemporal
   blue noise. What each does to bands, how visible it is in itself, its cost a
   pixel, the size of its tables, how it is licensed or patented if that is
   stated.
2. What shipped renderers do: the talk on rendering the game "Inside" (GDC 2016,
   to be confirmed) and its noise for fog, light and bloom; Skia's and
   Impeller's gradient dither; Vello; compositors on phones; browsers.
3. Fit with us: integer rules with equal bytes on every backend; layers blended
   with opacity and soft edges; content that moves over a fixed screen pattern
   against a pattern tied to the content; only damaged tiles redrawn; 8-bit
   against 10-bit and wider targets (OQ-70).
4. Where the noise belongs: at the paint, at the end of a layer, or once at the
   final write of the frame; what precision must be kept until then.
5. Other uses: soft shadows and light with fewer samples (the 2.5D plan), blur,
   frosted glass (many carry visible noise on purpose).

**Method.** Published talks, papers and source, with links; the Skia and Flutter
checkouts for what they do. Findings: `research/spinext-dither-findings.md`,
with two or three candidates to compare by eye on our own gradients later.
