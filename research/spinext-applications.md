# Charter: what Spinext's results mean beyond its benchmarks
Status: Started (2026-12-21, D-94)
Date: 2026-12-21 · From: the owner's three questions of 2026-12-21 ·
Related: [spinext-gpu-scaling-findings.md](spinext-gpu-scaling-findings.md),
[renderer-damage-findings.md](renderer-damage-findings.md),
[subgraph-reuse.md](subgraph-reuse.md),
[gpu-2d-state-of-the-art.md](gpu-2d-state-of-the-art.md),
[rive-renderer.md](rive-renderer.md), design/001, design/012 to 018

## Summary

Three studies, each a findings document of its own, none of which
builds or measures anything new: they read this repository's designs,
reports and tables, source already on this machine, and the web, and
say what follows, with what is measured kept apart from what is
inferred. Each ends with at most five proposals, ranked, each naming
the measurement or design that would test it.

## A. The damage swapchain, read again after Spinext

Shapeland's rendering strategy (plan/background.md "Rendering strategy:
near-optimal damage rects", design/001) was written before Spinext
existed: copy forward what last frame damaged, vector-render only this
frame's damage. Spinext since gained retained rasters, whole-pixel
move frames that skip rasterization, kept flats across zoom levels,
and measured costs per stage. Questions: which parts of the damage
design does a renderer with retained rasters make cheaper, unnecessary
or different (damage per tile against per rect; what a "damaged"
region costs when its rasters are kept; the full-render threshold;
what the swapchain's history must record); what the compositor-level
ideas (OQ-23, subgraph reuse) and Spinext's tile keys share; and what
is worth designing next. Findings:
`research/app-damage-swapchain.md`.

## B. A Rust UI framework on retained rasters; scrolling; text

How the UI framework built by Vello's authors (Xilem, with Masonry)
drives Vello: what it rebuilds and re-renders per frame, how it
scrolls, what it caches. Whether Spinext's retained rasters would
speed such a framework up (scrolling content above all), or whether
scrolling belongs to cached images composed by a compositor, as in
Flatland. Whether re-rendering text from outlines each frame can be
competitive with a rendered-glyph atlas, and whether the answer
differs for scripts with very many glyphs (CJK). And from this
repository: what the Glyph, Line and Paragraph cases of the harness
are, why Glyph is the fastest, and which of them a production UI would
resemble. Gathering notes:
`research/spinext-applications-notes/b-ui-text.md`; findings:
`research/app-ui-framework-text.md`.

## C. A cartoon side scroller with parallax

Whether Spinext could be the engine of a cartoon-style platformer
with parallax layers, or whether textured meshes serve it better. The
study states its assumptions (resolution, frame rate, counts of
characters and layers, how much animates per frame, zoom and
rotation, target hardware) and answers per assumption set, from
Spinext's measured costs per element and what such games do today.
Gathering notes: `research/spinext-applications-notes/c-scroller.md`;
findings: `research/app-side-scroller.md`.

## Method and rules

Gathering by cheaper models, synthesis by the strongest (the owner's
rule for research). Every claim about an outside project cites a URL
or a file at a pinned revision; nothing is downloaded or cloned (web
pages are read); no name from this machine goes into a query. Nothing
under `private/` is read. No code changes; no timing runs.
