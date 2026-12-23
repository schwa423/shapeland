# Gradients in Spinext: study charter

Status: Charter (2026-12-22). Findings go to
`spinext-gradients-findings.md`. Basis: OQ-25, OQ-26, OQ-52, D-103,
design/023, design/024.

## Why

Spinext draws solid colours only; images have an approved design
(design/024). The owner asked whether decisions being taken now could
make gradients slow or impossible later. Two are being taken: the
per-tile path (design/023) and the paint table (design/024).

## Questions

1. **Kinds.** Linear, radial, two-point conical, sweep; spread modes;
   stop counts seen in real content (SVG sets, Flutter, Android, CSS).
   Which few cover nearly everything?
2. **Exactness.** Can each kind be stated in integers so that `cpu`,
   `simd` and `metal` agree byte for byte, as R50 does for images? A
   formula, its range and its error for linear at least; what the square
   root and the arctangent cost; or the tolerance and what it does to
   conformance. Colour space, premultiplication, banding and dither.
3. **Evaluation.** Per pixel from stops, a ramp in a buffer, or a ramp
   as an image: work a pixel, memory, many stops, animated stops.
4. **Where the cost falls.** Only in the blend, or also in keys, sorts
   and opaque hiding? What an opaque gradient may hide. Compare the
   present path and the per-tile path.
5. **Frames with no gradient** pay nothing: how, given design/024's
   image form of the kernel. How many forms of the kernel would follow?
6. **Does anything approved close a door?** Name the rule or table and
   the smallest change that keeps it open.
7. **How others do it:** Vello (sparse strips and compute), Skia
   Graphite, Impeller, Forma; Vulkan and mobile GPUs.
8. **Soft shadows as a gradient-like paint** (OQ-52): one paragraph.

## Method

Reading and arithmetic only: the repo, the local Skia, Flutter and Vello
checkouts, the web. Small seeded checks in Python are fine. No kernel is
built or timed; list the measurements that would settle what is left.
