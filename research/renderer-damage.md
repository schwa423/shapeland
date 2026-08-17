# Research: renderer damage & retained-scene survey
Status: Executed 2026-08-17 — findings in
[renderer-damage-findings.md](renderer-damage-findings.md)
Related: OQ-8, OQ-19 · Feeds: design/002 (before approval, if findings contradict it), the `render` trait, upstream advocacy

## Why

Design 002's per-rect strategy repeats Vello scene processing for every
damage rect, every frame; 001's overlap policy and the whole damage-rect
thesis assume the renderer's cost concentrates on damaged *area*. Whether
that holds — and whether a retained/diffing renderer changes the
architecture — should be characterized from primary sources before the
renderer abstraction ossifies. Training-data impressions are explicitly not
trusted here; this survey works from current docs, source, issue trackers,
and design discussions.

## Subjects and questions

For each of **Vello** (primary), **Forma** (Fuchsia port target),
**Spinel**, and **Impeller** (comparative reference, C++/Flutter):

1. **Scene model.** Retained scene? Incremental mutation of sub-scenes /
   fragments? What is rebuilt per frame vs. reused (CPU-side encoding and
   GPU-side structures separately)?
2. **Damage support.** Native partial-render / damage-rect API? Retained
   binning/tiling reusable across frames? Actual cost model of rendering a
   sub-rect (does cost track rect area, scene size, or both)?
3. **Renderer-derived damage.** Could the renderer itself derive damage from
   scene mutation (Forma's per-tile diffing being the known example)? At
   what granularity does it report/apply it?
4. **Target interop.** Render-target import/export (external images, raw
   Vulkan/Metal handles), ownership contracts, readback support.
5. **Trajectory & advocacy.** Roadmap for effects/layers (OQ-8) and partial
   rendering; for Vello specifically: what concrete, well-motivated API asks
   would we take upstream (reified binning? damage rects in the public
   API?), and where do such discussions already exist (linebender zulip,
   GitHub issues)?

## Method

Web research (docs, source, issues, design docs, zulip archives) plus small
code-reading spikes; no benchmarking yet (that's M5's instrumentation, on
our own workloads).

## Deliverable

`research/renderer-damage-findings.md`: per-renderer characterization, an
impedance-mismatch matrix against Shapeland's needs, implications for the
`render` trait (consume-hints vs. derives-own-damage, target ownership),
and a shortlist of upstream asks. Resolves or refines OQ-19 and parts of
OQ-8; triggers revision of design/002 if contradicted.
