# Findings: dither and noise

Answers `research/spinext-dither.md`, 2026-12-24. Reading, plus one small model
in Python; nothing built, drawn or timed. SKIA is Skia at `152a8256`, FLUTTER
is Flutter at `31362466` (Impeller, under `engine/src/flutter/`), VELLO is
Vello at `9f56470`.

Marks: [R] read at the source, [S] from a search summary only, [C] computed
here, [I] inferred, [G] guessed. Web pages were read through a summarising
tool, so [R] on a page is a step weaker than [R] on code; [R3] is its text.

## In plain words

- **Dither works, and it can be exact.** A band is a rounding error that is the
  same over many pixels. Dither rounds neighbours differently, so the average
  is right. With a fixed table and integers every backend gives equal bytes,
  and only the pixels that were damaged need drawing again.
- **The kind of noise matters less for the average than for the look.** The 8 ×
  8 pattern Skia and Flutter use, gradient noise and blue noise all remove the
  bands about equally in our model [C]. They differ in what the eye sees: a
  grid, faint hatching, or an even grain. Blue noise is the one the literature
  prefers.
- **Where the noise goes matters more.** Added when the paint makes its colour,
  most of it is lost as soon as the shape is translucent, because the opacity
  step rounds again. At 30 % opacity the dither removed under a third of the
  error [C]. Doing the paint's rounding and the opacity's rounding as one step
  brings it all back [C].
- **A translucent layer over a dithered gradient still spoils it.** Only wider
  numbers until the end of the frame cure that (OQ-28, candidate B).
- **"Inside" animates its noise and lets temporal antialiasing average it.** We
  have no such pass, and noise that changes each frame would redraw the whole
  screen. We can take its blue noise, not its animation.

**Proposed:** (A) blue noise from a 64 × 64 table, one level wide, in the
source-colour step; (B) the ordered 8 × 8 pattern in the same place, as the
control; (C) blue noise at the final write, later, with wider intermediates.

## 1. The kinds

"Bands" and the figures are from the model of section 6: how much error is left
after a blur of 4 px stands in for the eye; no dither leaves 0.265 of a level.

| Kind | Bands | Visible pattern | Cost a pixel | Table | In motion | Exact integers |
|---|---|---|---|---|---|---|
| None | all | the bands | 0 | 0 | bands slide | yes |
| Ordered 8 × 8 (Bayer) | gone: 0.004 [C] | regular grid; Wronski advises against it [R1] | a few bit operations, or a load | 0 or 64 B | grid still or carried, by choice (section 4) | trivial |
| White noise | mostly: 0.033 [C] | clumps [R1] | a hash | 0 | coarse grain | yes, with an integer hash |
| Interleaved gradient noise | gone: 0.009 [C] | faint hatching, less than Bayer [R1] | two multiplies, some shifts | 0 | made for temporal antialiasing [R2] | yes: below |
| R2 lattice, triangle wave | gone: 0.004 [C] | slanted weave [G] | two multiplies | 0 | not studied | trivial: 16-bit wrap |
| Blue noise (void and cluster) | gone: 0.005 [C] | even fine grain, no clumps [R1] | one load | 4 KB at 64 × 64 | good still or carried; white over time if reseeded each frame [R3] | trivial: the table is the rule |
| The same, triangular, two levels wide | gone: 0.025 [C] | more grain, but the same amount everywhere | two loads | the same | the same | needs a rule at 0 and 255 |
| Spatiotemporal blue noise | as blue noise in one frame [R4] | the same | one load | 64 to 256 KB, one byte a texel [R3] | best when frames are averaged | table yes, frame number no (section 4) |

- **Interleaved gradient noise** is Jimenez's, 2014 [R2]: the fraction of 52.98
  times the fraction of a weighted sum of x and y. In wrapping 32-bit integers
  it comes within 0.004 of the real formula to 16,384 px [C]. With 16-bit
  weights it becomes some other pattern [C].
- **One level wide or two.** Uniform noise one level wide leaves a value that
  is already whole unchanged, and never leaves 0..255. Its grain fades where
  the value is near a whole level, so a faint band *of grain* can remain.
  Triangular noise two levels wide has none of that, and Gjøl [R5], Peters [R6]
  and Wronski [R1] all recommend it. The price is that it disturbs whole values
  and clips near black and white, for which Gjøl narrows it at the ends [R5].
  We start with one level because a pixel that needs no dither should not
  change [I].
- **Channels.** Usually each has its own noise [R6]; section 3 says why not
  here.

**Licences and patents** (as the pages state them; not legal advice).

- Void and cluster: US 5,535,020 (Ulichney, filed 1992) is listed as expired
  [R7]. Peters' ready textures are CC0 [R6].
- Spatiotemporal blue noise: NVIDIA's code and textures come under its own
  licences, one for research only and one for its SDKs [R8]. Two patents on
  vector-valued masks over space and time are listed as active to 2041 [R9];
  their claims did not load, so their reach is not known. We do not need
  either.
- Our own table takes about a second to make [R3]; the bytes would be
  committed.

## 2. What is shipped

**"Inside".** The talk is "Low Complexity, High Fidelity: The Rendering of
INSIDE", GDC 2016, by Mikkel Gjøl and Mikkel Svendsen of Playdead; it was also
given at GDC Europe [R10, R11]. **I could not read the slides:** the file is
too large for the reading tool and I did not fetch it another way. What others
and Gjøl's own later pages say:

- Dither against bands is one of the talk's subjects, by its own summary [R11].
- The noise is blue. Each frame reads the texture at a new offset taken from a
  low-discrepancy sequence. The NVIDIA paper notes that this makes it white
  over time [R3]. The paper also names triangular noise as a subject of the
  talk.
- Fog and light shafts are computed at half resolution, then enlarged with four
  samples at blue-noise positions that are tested against depth. The spread
  helps the temporal pass accept its history [R12].
- Three samples a ray with noise, where 24 had been the comparison: [S] only,
  from a machine summary of the video. Do not rely on it.
- **Translucent layers:** the hardware may round a colour before blending and
  lose its dither, so noise goes into alpha too, about ten times larger in
  Gjøl's example; for "Inside" it was set by hand for each object [R5]. That is
  our opacity problem, cured by eye rather than by arithmetic.
- "Banding in Games", 2014 [R10], not read. Bloom: nothing found.

**2D renderers.**

- **Skia:** the 8 × 8 ordered pattern, one level of the target wide, indexed by
  device pixel, cut to alpha [R, SKIA `src/opts/SkRasterPipeline_opts.h:2418`,
  `src/gpu/DitherUtils.cpp:21`, `src/sksl/sksl_graphite_frag.sksl:695`]. Only
  when the paint asks, and for 8 bits only for paints that are not one colour
  [`src/core/SkPaintPriv.cpp:113`]. It is added to the paint's colour, before
  coverage and blending. A comment wishes the pattern's origin could be
  anchored [`src/core/SkCanvas.cpp:1052`].
- **What it cost Skia:** a frame of hundreds of overlapping gradients took 1.26
  times as long with a table on a desktop GPU, and 1.58 to 1.98 times on three
  phones. The arithmetic form was slower than the table on all four [R,
  `src/gpu/ganesh/SkGr.cpp:321`].
- **Impeller:** the same pattern, but 1/64 wide, which is four levels of an
  8-bit target; gradients only, no blur or shadow; five shaders call it [R,
  FLUTTER `impeller/compiler/shader_lib/impeller/dithering.glsl:11`]. Flutter's
  notes say that gradients will stay the only use [R13].
- **Vello:** none at that commit [R]. An open issue of 2025 asks for it, wants
  it the same on every run, and would tie it to the path rather than the screen
  [R14].
- **Firefox:** gradient dither is marked fixed for release 145; the bugs tell
  of failed comparison tests and a pattern offset that varied from run to run
  [R15]. One says Chromium asks Skia for dither on gradients.
- **Android's compositor:** sets Skia's dither on a layer only when it dims the
  layer or squeezes HDR into 8 bits [R16]. No noise in the Android 11 blur
  filter [R17]. **Apple's compositor:** nothing found.

## 3. Where the noise goes

The figures are the error left after the 4 px blur, in levels, for a slow ramp
[C]:

| Place | Opaque | At 30 % opacity | Under a 30 % black layer |
|---|---|---|---|
| No dither | 0.265 | 0.327 | 0.332 |
| At the paint (R50's rounding) | 0.005 | 0.231 | 0.188 |
| In the source colour (R38), one rounding | 0.005 | 0.005 | 0.188 [I] |
| At the final write, 16-bit intermediates | 0.005 | 0.005 [I] | 0.005 [I] |

- **At the paint** is what design/029 describes and Skia does.
- **In the source colour** (candidates A and B). Keep the paint's value P with
  8 more bits, and round once, with the threshold t (0..255) in place of the
  half:

      src_c = ⌊(P_c·s + 255·t) / (255·256)⌋,   the same t for r, g, b, a

  Every product is below 2^24. One t for all four channels keeps colour at or
  below alpha with no clamp, and at s = 255 a whole level stays as it is:
  200,000 random cases, no exception [C]. This is a second form of R38 for
  paints marked with the kept bit; solid colours keep today's rule. A coverage
  image (a soft shadow, a blur enlarged by 2^m) needs its byte kept wider too,
  and the colour multiplied before the one rounding [I].
- **At the end of a layer** helps only if its buffer is wider than 8 bits.
- **At the final write** cures every case, stacks of translucent layers
  included, and is one load a pixel however many paints there are. It needs
  16-bit intermediates (OQ-28 B): twice the tile's stack memory and new
  goldens. 8 bits below the target's level are enough for the threshold; what a
  deep stack needs on top was not computed. It also puts grain on flat
  translucent colours whose exact value is not a whole level, unless a tile
  without soft paints is told to round plainly [I].

## 4. Fit with our rules

- **Equal bytes.** Both forms are pure integer rules of the pixel's position
  and the frame. The table's 4,096 bytes become part of the rule. No budget of
  OQ-62 is asked for. If a backend may some day differ slightly before the
  rounding, dither scatters the changed pixels where bands would line them up,
  which is the kinder case for a rule on clusters [I].
- **Damage.** With no frame number in the rule, a pixel drawn again gives the
  same byte, so damage stays as it is. With a frame number, every dithered
  pixel changes every frame: all of it is damage, for ever. Reseeding only what
  is redrawn breaks "damage equals full". So noise that changes over time is
  out for content that rests.
- **Tied to the screen or to the content.** Tied to the paint's whole-pixel
  origin, a moved gradient keeps its values (P9) and a kept layer its bytes;
  the grain travels with the shape. Tied to the screen, P9 fails, and the shape
  slides behind a fixed grain. **For A and B: the paint's origin.** A shape cut
  into pieces must give all pieces one origin, or the pattern shows seams. The
  final write (C) knows only the screen.
- **What it breaks.** P8 (an image equals a group's buffer) for marked paints.
- **More bits (OQ-70).** Noise is one level of the target, whatever the target:
  at 10 bits a quarter as strong, with the same table. Add it in the encoding
  that is rounded, not in linear light [R6]. Bands at 10 bits are a quarter as
  high; whether they still show was not settled.

## 5. Other uses

- **Light falling off over a plane** (the 2.5D plan) is a long shallow ramp,
  the worst case for bands. The same table serves at its rounding.
- **Soft shadows with few samples:** not now. design/022, 3c, gives the
  parallel planes' soft shadow as a blur of the sharp one, with no sampling.
  Few samples plus noise lean on averaging over frames, which we do not have;
  without it the grain stays visible [I].
- **Blur:** the enlargement from a small image is a paint (R50), so A covers
  it. Bands made inside the blur's own 8-bit passes are not cured there [I];
  those passes would need wider texels or dither of their own.
- **Frosted glass** is another thing: grain meant to be seen. Microsoft's
  Acrylic lists a noise layer on top of blur and tint, for texture [R18]. For
  us that is content: a tiled image at low opacity, needing only the repeat
  kind of design/029. The same blue-noise table can be the image.

## 6. The candidates, and how to compare them

| | A. Blue noise in R38 | B. Ordered 8 × 8 in R38 | C. Blue noise at the final write |
|---|---|---|---|
| Why | best look for one load; survives opacity and soft edges | what Skia ships, with its opacity loss mended; no table | cures every case at one place |
| Needs | a 4 KB table; a second form of R38; wider paint values | the same without the table | OQ-28 B first |
| Weak at | translucent layers above it | the same; a grid that may show | memory a tile; tied to the screen |

If the load proves dear on a phone, integer gradient noise can stand in for A's
table; Skia's figures suggest it will not, since its table won.

**By eye, on the target display:** a dark ramp of 8 levels over 2,048 px, a
ramp to transparent, a wide shadow at 20 %, a blur enlarged 8 times; each
still, panned by whole pixels and by fractions, at 1× and magnified; none, A,
B, and A with the triangular form. Then one timing on a frame of gradients.

**The model.** 320 × 96 px, one level every 128 px, exact values against
rounded bytes, blurred with sigma 4 px, root mean square. The blue noise there
was 32 × 32, made by void and cluster. Not modelled: the eye, dark against
bright, colour, a tile's edge every 64 px.

## Not known

The slides of "Inside" at first hand (sample counts, bloom, formats); what the
NVIDIA patents claim; Apple's compositor; Android's blur after version 11; any
time on our GPUs; which of A and B looks better.

## Sources

Two slips: robots.txt files were read only after the first round of pages. One
address used then (a short form of NVIDIA's article) proved excluded; that
reading was dropped and the permitted address read. Two Bugzilla pages were
read together where the site asks for 30 seconds between pages.

[R1] [Wronski, dithering part three](https://bartwronski.com/2016/10/30/dithering-part-three-real-world-2d-quantization-dithering/); [R2] [Wolfe on interleaved gradient noise](https://blog.demofox.org/2022/01/01/interleaved-gradient-noise-a-different-kind-of-low-discrepancy-sequence/); Jimenez's own slides not read;
[R3] [Wolfe and others, spatiotemporal blue noise](https://arxiv.org/abs/2112.09629), the paper's text; [R4] [NVIDIA's article on it](https://developer.nvidia.com/blog/rendering-in-real-time-with-spatiotemporal-blue-noise-textures-part-1);
[R5] [Gjøl, banding in Linelight](https://pixelmager.github.io/linelight/banding); [R6] [Peters, free blue noise textures](https://momentsingraphics.de/BlueNoise.html);
[R7] [US 5,535,020](https://patents.google.com/patent/US5535020A/en); [R8] [Licence of NVIDIA's code](https://github.com/NVIDIA-RTX/STBN/blob/main/License.txt);
[R9] [US 11,727,621](https://patents.google.com/patent/US11727621B2/en), [US 12,154,213](https://patents.google.com/patent/US12154213B2/en); [R10] [Playdead's list of talks](https://blog.playdead.com/articles/inside_presentations/inside_publications.html);
[R11] [GDC Vault, the session](https://www.gdcvault.com/play/1023002/); GDC Europe also at [80.lv](https://80.lv/articles/the-rendering-of-inside-low-complexity-high-fidelity); [R12] [Gjøl, depth-aware upsampling](https://pixelmager.github.io/depth_aware_upsampling/upsampling);
[R13] [Flutter, enableDithering](https://docs.flutter.dev/release/breaking-changes/paint-enableDithering); [R14] [Vello issue 856](https://github.com/linebender/vello/issues/856);
[R15] Mozilla bugs [627771](https://bugzilla.mozilla.org/show_bug.cgi?id=627771), [1968618](https://bugzilla.mozilla.org/show_bug.cgi?id=1968618); [R16] [Android, SkiaRenderEngine.cpp](https://android.googlesource.com/platform/frameworks/native/+/refs/heads/main/libs/renderengine/skia/SkiaRenderEngine.cpp);
[R17] [Android 11, BlurFilter.cpp](https://android.googlesource.com/platform/frameworks/native/+/refs/heads/android11-release/libs/renderengine/gl/filters/BlurFilter.cpp); [R18] [Microsoft, Acrylic](https://learn.microsoft.com/en-us/windows/apps/design/style/acrylic).
