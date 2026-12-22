# Effects taxonomy: charter

Status: charter (2026-12-22); findings in
`research/effects-taxonomy-findings.md` when run. Gatherers' notes, one
file an area, in `research/effects-taxonomy-notes/`.
Feeds: OQ-8 (effects in Vello), `plan/background.md` "Effects attached
to scene-graph nodes".

## Goal

A taxonomy of 2D visual effects as UIs need them, and how renderers
and compositors provide them, to inform the API shape of a
compositor-style vector scene graph (Shapeland, with the Spinext
renderer). Not a plan to reimplement any library. The reader is a
Fuchsia graphics expert: skip basics, be precise.

## The question it serves

Is "arbitrary nested effects" (layers plus filter graphs) the right
API shape for a compositor, or does a compositor do better with a
small set of composable node properties and special cases
(rounded-corner clip, backdrop blur region, hole punch for video or
protected content, overlay planes)? Options with evidence; recommend
only where the evidence is strong.

## Part 1: the effects

Classify by what is computed, not by library:
- paint sources (gradients, images, patterns, noise, custom shaders)
- geometry modifiers (stroking, dashing, corner rounding, trimming)
- coverage modifiers (mask blur, soft clips, clip shapes, AA)
- compositing (blend modes, group opacity, isolation, layers)
- neighbourhood filters (blur, morphology, drop shadow, displacement,
  convolution)
- colour transforms (matrices, tables, colour spaces, dithering)
- backdrop-reading effects (backdrop blur, backdrop blend)
- elevation shadows; text-specific effects; image sampling

For each: what it computes; inputs; per geometry, per paint, per
layer, or backdrop-reading; needs an offscreen surface or not; how
bounds grow; local (each output pixel from the pixel beneath) or
neighbourhood; commutes with transform, clip and opacity or not.

## Part 2: exemplar renderers, the same questions for each

Skia and Impeller on equal footing, and Vello as a third, smaller
exemplar (Shapeland sits on it; OQ-8). For each: how every effect of
Part 1 is expressed in its API, and how it is implemented (which need
offscreen passes, which are single-pass shaders, which are CPU-side
geometry).

Impeller in particular, as a design that reacts to Skia:
- what it traded away and what it gained, in its authors' words and
  in observed results;
- speed against Skia: steady-state frame time, worst frame, startup;
  is the gain mostly the removal of shader-compilation jank, or also
  throughput? Benchmarks, issue trackers and talks, with dates, since
  this has changed across releases;
- which Skia effects it cannot express or restricts; for each,
  whether that follows from its design or is unprioritized work (cite
  the issue or design note).

Also Skia's own response to the same problems (Graphite), briefly.

## Part 3: consumers

How these expose and restrict effects, and what they special-case:
- Flutter's framework layer above either engine (layer tree, repaint
  boundaries, raster cache);
- Android: RenderNode properties, RenderEffect, HWUI, SurfaceFlinger
  and RenderEngine (blur regions, shadows, rounded corners);
- Chrome: cc paint ops, the effect property tree, render surfaces,
  backdrop-filter, rounded-corner and mask fast paths;
- Fuchsia: Scenic and Flatland (opacity, colour correction, flips,
  blend modes, hole punch);
- Core Animation and CSS/SVG filters, briefly, as fixed-property and
  declarative-graph models.

For each effect: how often real UIs use it (cite evidence or say none
was found), and the fast path where one exists.

## Standing question for every area: retention

What is kept from frame to frame for this effect (rasterized layers,
blurred results, shadow geometry, tessellations, pipelines), keyed by
what, invalidated by what. Which parameters animate without redoing
the work (opacity and transform, say, against blur radius). Any cache
that was added and later removed or restricted because it cost more
than it saved, and why.

## Target platforms

The work is on macOS and Metal today; Android on Vulkan will be an
important target (D-103). So for every effect the notes and the
synthesis separate what holds on a desktop-class GPU from what holds
on a mobile tile-based GPU: the cost of an extra render pass and of
reading the destination (framebuffer fetch, input attachments, a
copy), MSAA resolve, memory bandwidth, pipeline compilation and its
caches on Vulkan, and what the Android compositor and hardware
composer take over (rounded corners, blur, hole punch, overlays).
Measurements are kept apart by platform and backend, never averaged
across them.
Devices that fall back to GLES are out of scope (Josh, 2026-12-22):
what a renderer does on its GLES fallback is recorded only where it
explains a Vulkan or Metal number.

## Precedent for the API's shape

Fuchsia has an Effects API in review: a small closed set of effect kinds
attached to a transform, behind a TrustedFlatland capability
(`effects-taxonomy-notes/fuchsia-ca-css.md` section 1.5). The owner
imagines a Vector API introduced under a similar gate (OQ-50). The
synthesis treats this as the nearest precedent for the API question, and
says for each effect whether it fits that shape: attached to a subtree,
group opacity on the output, a fallback to the unmodified input, and
retention keyed on inputs and parameters separately.

## Part 4: what it means for a vector scene graph (synthesis only)

Per effect class: how it widens damage; whether damage comes to depend
on content beneath or around it; whether retained coverage stays valid
under it; whether a subtree must become pixels, and whether knowing
the path geometry lets less be materialized than an image compositor
would; where it could live (inside a picture, on a node over a subtree
other components contributed, in the compositor); how it meets the
2.5D lighting and shadows of `plan/background.md`. Constraint: the
renderer boundary stays narrow, with no effect logic a drop-in
renderer would have to implement. Then the API-shape options: what
each can express, what it costs, and which exemplars and consumers
chose it.

## Method

Round 1: Opus gatherers, one an area, each writing a notes file of
facts with sources, plus what it looked for and did not find. Areas:
`skia-paint` (paint sources, colour filters, mask filters, path
effects, blenders, runtime effects); `skia-layers` (layers, image
filters, clips, backdrop, shadows; Ganesh and Graphite);
`impeller-design` (architecture, effect coverage against Skia, what is
missing and why); `impeller-speed` (speed against Skia, with dates);
`flutter-framework`; `android`; `chrome`; `fuchsia-ca-css` (Scenic,
Flatland, Core Animation, CSS/SVG filters); `vello`.
Round 2: a Fable pass lists gaps and contradictions; targeted
gatherers fill them; a verifier checks the load-bearing claims against
their sources. Synthesis: Fable. Anything from memory is marked. No
long quotations.

## Sources

- The web (public documentation, source browsers, issue trackers,
  talks). No project, owner or path detail in any request.
- Local read-only checkouts: Skia at `~/hacking/skia` and Flutter
  (with the engine and Impeller) at `~/hacking/flutter-2026`, shallow
  clones of 2026-12-22; Fuchsia at `/Users/josh/fuchsia` (Scenic and
  Flatland; **not** Spinel or its sort library, which stay closed to
  agents); Vello as pinned in this workspace's cargo checkouts.
  Nothing in them is built or run.

Two local, unpublished Fuchsia sources may be quoted here (the owner's
permission, 2026-12-22): the GPU timings measured on a Pixel 9 (Mali-G715)
and a Pixel 10 Pro (PowerVR DXT-48-1536) for a compositor renderer, and the
Effects API planning notes. Notes name them by title, without local paths,
and keep measured times apart from the planning notes' modelled ones.

## Deliverable

`research/effects-taxonomy-findings.md`: the taxonomy as tables, the
exemplar comparison, the retention findings, the API-shape options,
and open questions for the owner. No code, no design doc, no
measurements.

## Rules for every gatherer

- Write only your own notes file,
  `research/effects-taxonomy-notes/<area>.md`. No git command that
  changes anything; no build; nothing executed from a checkout.
- Every fact carries its source: a URL, or a checkout path with the
  file and line. Mark anything from memory as "(memory)". Prefer the
  source code to a blog post where both exist. Give dates for claims
  that change over time (performance, feature status).
- At most one short quotation a source (under 15 words); otherwise
  paraphrase.
- Notes file form: a table or list of facts by the charter's
  questions for your area; a "Retention" section; "Looked for and not
  found"; "Contradictions between sources"; "Leads for other areas".
- Do not read `/Users/josh/code/shapeland/private`, any
  `names.local.tsv`, or under `/Users/josh/fuchsia` anything of
  Spinel (`src/graphics/lib/compute`) or its sort library.
- Hand back at most 250 words: the five findings that matter most,
  and what you could not establish. The detail is the notes file.
