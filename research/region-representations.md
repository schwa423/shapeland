# Research notes: region representations & rectangle optimality
Status: Notes from discussion (2026-08-17); theory citations web-verified, practice claims cross-checked against research/renderer-damage-findings.md
Related: OQ-17, OQ-6, design/001

**Question:** is pixman-style region algebra state-of-the-art, or does
computational geometry offer more rectangle-count-optimal solutions that are
still efficient (perhaps only up to a bounded N)?

## Pixman / X11 y-x banding

A *canonical form* optimized for fast set algebra: the region is sliced into
horizontal bands, each holding disjoint x-sorted rects; union/intersect/
subtract are linear merge passes and equality is trivial. Not count-optimal
by design — every rect splits at every band boundary (a tall rect crossing k
bands becomes k pieces). Its virtue is predictable O(n) ops over arbitrary
n, plus canonicality.

## Theory: partition is easy, cover is hard

- **Minimum disjoint partition** of a rectilinear region into rectangles is
  polynomial: connect concave vertices by chords, build the bipartite graph
  of crossing horizontal/vertical chords, take a maximum independent set via
  matching — [Ohtsuki's O(n^2.5) algorithm](https://link.springer.com/chapter/10.1007/0-387-23830-1_7),
  improved to [O(n log log n) for simple polygons](https://dl.acm.org/doi/10.1145/73833.73871)
  (see also [Sahni et al., fast partition algorithms](https://www.cise.ufl.edu/~sahni/papers/part.pdf)).
  At damage-region sizes (tens of vertices) even the O(n^2.5) form is
  negligible — usable as an *offline oracle*.
- **Minimum cover** (overlap allowed) is NP-hard even for hole-free
  polygons — Culberson & Reckhow,
  ["Covering polygons is hard"](https://www.semanticscholar.org/paper/Covering-polygons-is-hard-Culberson-Reckhow/523fecbc26f5738761ad84382b7fbd3f366c9d7e)
  (J. Algorithms 1994); [no PTAS for interior cover unless P=NP](https://link.springer.com/content/pdf/10.1007/BF02523677.pdf).
  For damage, overlap is a *cost* (double rendering), so the NP-hard variant
  is the one we don't want anyway.

## Why rect-count optimality is the wrong objective for damage

Real cost ≈ `Σ per-rect overhead + α·covered area (incl. false area from
merges) + β·overlap area`. Count-minimality of the *exact* region ignores
that merging (adding false area) often wins when per-rect overhead is high —
precisely the regime of per-rect binning / scissored render passes. The
honest problem is **cover the true damage with ≤ CAP rects minimizing added
area**: k-clustering-shaped, NP-hard in general, but with CAP ≤ 16 the
greedy min-waste merge (design/001's policy, also standard in production
compositors) is near-optimal. M5 idea: brute-force the true optimum for
small inputs offline and report the greedy's regret, making "near-optimal"
a measured number.

## What practice moved to: tile grids

WebRender picture caching, Forma's 16×16 per-tile diffing, and
vello_hybrid's strip culling (see renderer-damage-findings.md) all use fixed
tile grids: a dirty bitmask is exact at tile resolution, allocation-free,
O(1) per op, trivially canonical.

**Candidate for 001's disjoint view** (needed anyway — vello PR #1737
requires pairwise-disjoint scissor rects): rasterize the ≤ CAP
possibly-overlapping rects into a coarse stack-allocated bitmask (64×64 grid
= 512 bytes), then extract disjoint rects by row-run + vertical merging.
Near-minimal counts on realistic damage, zero heap, composes with the
bounded greedy merge. Poly-time optimal partition stays available as the
audit oracle.

## Verdict

Pixman remains state-of-practice for exact region algebra over arbitrary n;
nothing beats it at that game. For bounded-N damage tracking, bounded greedy
merge + tile-bitmask disjointification is simpler and closer to
*cost*-optimal, with exact-partition theory (polynomial) available offline.
