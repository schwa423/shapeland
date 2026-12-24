# 035 — Effects: cost is reported, not limited
Status: Draft
Amends: [design/022](022-effects.md): section 1 ("Allowances", "The fallback is the server's"), the last paragraph of section 4, section 6 ("Allowance", "Fallback"), Q5, Q6, and what steps e1 and e8 decide. Basis: D-152. Answers OQ-54 in part. Figures: [research/spinext-backdrop-limit.md](../research/spinext-backdrop-limit.md).

## Summary

**The effects code draws every effect it is asked to draw. No count, and no figure of time or area inside it, replaces an effect with its fallback. Before a frame is rendered it says what each effect costs, in figures that follow from the scene alone; afterwards the measured GPU time, to the display's owner only. A caller may set limits in those same figures, on itself or on a session it embeds; what a limit refuses is drawn as its fallback and named in a list that comes with the same frame, and a client is told its limits before they apply. Memory is the one limit that is always there, and it is reported in the same list.**

## Terms

- **Fallback** (design/022): an effect's unmodified input drawn in its place; for a frosted panel, its content over the sharp backdrop; for a shadow, nothing. **Refusal**: the decision that an effect falls back.
- **Frosted panel**: a node with `BackdropBlur`. **Second render**: what lies beneath it, rendered again to be blurred.
- **Charge**: what an effect costs if nothing kept can be reused, from the scene alone, in three figures. **Area drawn again**: pixels rendered a second time (a frosted panel's region grown by the blur's reach; a `Blur`'s kept input; a path shadow's raster; 0 for a closed-form shadow). **Passes**: m + 3 for a blur or a frosted panel. **Bytes**: as design/022 section 4. **Work**: the same three for what this frame in fact makes; all 0 when everything kept is reused.
- **Root session**: the one that holds the display. **Embedder**: a session that shows another in a viewport.
- Marks: [R] read in the source; [I] inferred; ° a threshold; "today" is the code as built.

## Context

Today a display draws 16 effects and 1 frosted panel; the rest fall back, and nobody is told (Q6 of design/022). The 1 comes from a time on one GPU: a quarter of 3840 × 2160 costs 1.79 ms for its second render. On that same GPU a megapixel costs 0.56 to 0.81 ms by content, and a strip with 1.6 to 1.8 times a sixteenth's area costs the same as it. So neither a count nor an area is a time, and a time is true of one device. The layer above knows what it wants on screen and which device it is on; the effects code knows what the request costs. Each says its part.

## Goals / Non-goals

Goals: every place where cost changes a picture, settled; the report; a caller's limits; embedded sessions; memory; a growing panel; the code and tests that change. Non-goals: making effects cheaper (one second render shared among panels stays in the study); the gates and grants of design/022 section 6, which are about trust and stand; any change to `SPEC.md`, a renderer or the `Renderer` traits.

## Design

### 1. Every place where cost changes a picture today, and what becomes of it

| Today [R] | Where | Becomes |
|---|---|---|
| 1 frosted panel a display (4° in design/022) | `Limits::backdrops`, `decide` | **gone**: every one is drawn. An embedded session still has none unless its embedder names a number, which is a grant and not a cost rule |
| 16 effects a display | `Limits::effects`, `decide` | **gone as a built-in** (Q1): it stood for a pass count; passes are reported and a caller may limit them |
| 6° display areas of bytes | `Limits::display_areas` | **stays**, as the root's setting with this default (section 5); a refusal is reported |
| Depth 4° across sessions | `Reason::Depth` | stays, a stated limit of the API; now reported (Q1) |
| A sigma whose passes would read over 256 texels on an axis; an image larger than the renderer holds | `Blurs` (`is_in_reach`, `validate`), told as `Reason::Transform`; `shadow.rs` (`is_within_limits`), told to nobody | stay, since the mechanism cannot do it; reported under a reason of their own, `Size` |
| A whole shadow far larger than the display, over the bytes | `Shadows` | stays (bytes); reported |
| A transform not honoured; a capture without effects; a renderer with no image item | `decide` | not cost, unchanged; they appear in the same list |
| A sigma under 0.3° texel, drawn as the input | `draws_input` | unchanged and not reported: below what can be seen, and in the contract |
| Kept images of effects not drawn, let go to make room | `make_room` | unchanged: it changes time, never a picture |
| e1's rule (a path shadow over 0.5 ms° may not animate) and e8's (1 panel if a quarter costs over 1 ms°) | design/022, Steps | **struck**: times on one GPU. Only e8's is in code, as the 1 above |

"Fixed-cost kernels only" (section 6) stays: it is about what time may reveal, not about load.

### 2. What is reported, when, to whom

| | Charge and work | Refusals | Measured GPU time |
|---|---|---|---|
| What | a node: area drawn again, passes, bytes; and what is left under each limit in force | a node; a reason (`Memory`, `Limit(which)`, `Depth`, `Size`, `Transform`, `Renderer`); what it needed; what was left | a frame number; a kind (second or fragment render, blur, shadows, copy); seconds |
| Known | before the frame is rendered | before the frame is rendered | when the GPU has finished: with a later frame, never waited for [I: one to three frames] |
| To | the node's session; an embedder sees each viewport's sums | the node's session, and whoever set the limit | **the root session only** (Q3) |

- **Asking ahead.** The charge is a pure function of a scene and limits. A caller may ask it of a scene it has not shown (the last frame of an animation) and gets what that frame would give. No GPU is touched.
- **Why time goes to the root only.** A frosted panel kept from the last frame costs nothing, so its time says whether the content beneath, perhaps another session's, changed; and a second render's time follows that content. The root may pass on what it chooses.
- **What the time cannot tell apart.** (1) Shadows remade in one frame share a pass an atlas page: one time for all [R]. (2) What an effect does to the frame's own render: its image is dearer to draw than a colour (15 to 17% over a whole surface) and may hide content; that is inside the frame's time. (3) The GPU's speed step: one probe read 255 to 679 µs within one run. Times are therefore given beside the frame's work, so the layer above can fit a rule of its own to its own device.

### 3. The interface, and its core-portable part

The core-portable subset names no effect kind (design/022) and still does not. It gains three plain records, carried beside a frame's presentation feedback:

    NodeCost   { node, redrawn_px: u64, passes: u32, bytes: u64 }     // one for the charge, one for the work
    Refusal    { node, reason, needed: u64, left: u64 }
    CostLimits { redrawn_px, passes, bytes, backdrops: Option<_> }    // on a viewport, or on the display

`FrameCost { frame, costs, refusals, left }` goes to a session with each frame in which it differs from the last. What a reason or a kind means, and the function that computes charges, stay in `shapeland-effects`, prototype-only. On Fuchsia the records would ride Flatland's per-frame feedback [I].

### 4. A caller's limits, and embedded sessions

- **Units:** only the charge's (area drawn again a frame, passes a frame, bytes) and a number of frosted panels. All follow from the scene alone, so a refusal never depends on what happens to be kept or on a clock: design/022's rule for every fallback, kept. There is no limit in time anywhere.
- **On itself:** the root may set `CostLimits` on its display. Unset, only bytes limit it.
- **On a client it does not trust:** an embedder sets `CostLimits` on the viewport (today's `Share`, grown). Named limits plus the embedder's own use never pass what the embedder holds, as today. Unnamed: no limit in area or passes; bytes split as design/022 section 1 says; no frosted panel.
- **Over a limit** the front-most are kept, an enclosing effect before what is inside it, as today. The rest fall back and are listed with that frame (Q2).
- **How a client learns:** its limits arrive as an event when the viewport is linked and at each change, before the first frame they apply to; then `left` in each `FrameCost`. With named limits, what a client is told follows from its own scene and those numbers alone. With an unnamed share of bytes it also learns how much its siblings use: an embedder that minds names the bytes.
- **Errors, not lists,** stay for what is wrong in any frame: a `BackdropBlur` without a clip, or inside another effect.

### 5. Memory, the hard limit

1. **The stated bytes** (6° display areas; the root may change it). Decided before rendering, from the charge: an effect that does not fit falls back in that frame, from the outside in, and is listed as `Memory`. On screen: the whole frame, with that effect's fallback. Today's rule, plus the report.
2. **The device refuses an allocation within the stated bytes.** Today the frame fails with a message and nothing new is shown [R]. Proposed (Q4): kept images of effects not drawn are let go and the allocation is tried once more; if it fails again, that effect falls back in this frame, the display's byte limit is lowered to what was held at that moment, and the root is told `MemoryLowered { from, to }`. Later frames are again decided from the scene and a number, which the root may raise. A pass that fails while running stays design/030's case.

### 6. A panel that grows

- **No caller limit:** every frame is drawn in full. A resize reuses nothing, so each frame's work is its charge, and the charge of the last frame, asked ahead, is the dearest. Frames may come late: the layer above weighs that, with the times of the frames before.
- **Under a limit, or at the bytes:** at some size the panel, or one behind it, changes to its fallback in one frame. It is listed in that frame; `left` shrank in the frames before; asking ahead tells it before the first frame. It returns at the same size on the way back, since nothing of the past is used.
- **Not solved:** which panel goes. With the front-most kept, a growing front panel can put out one behind it (OQ-94).

### 7. What changes, by name

| File | Change |
|---|---|
| `crates/effects/src/limits.rs` | `Limits::effects` and `Limits::backdrops` go; depth, display areas and least sigma stay |
| `crates/effects/src/allowance.rs` | `Share` becomes `CostLimits`; `EffectEntry` and `ShadowEntry` carry area and passes; `Reason::Allowance` splits into `Memory` and `Limit(which)`; `Reason::Size` is new; `Decisions` carries charges, refusals with figures and what is left; the root holds no count |
| `crates/effects/src/cost.rs` (new) | the three records, `FrameCost`, and who is told what, as a function |
| `spinext-effects`: `blurs.rs`, `backdrop.rs`, `gpu.rs` | entries filled with area and passes (`Backdrops::second_render` exists); `Size` for reach and image size; `PassTime` gains the frame, and a call gives finished times without waiting; section 5's refusal path |
| `spinext-timing`: `cards/play.rs`, `cards/shadow.rs`, the demo's readout and options | the player keeps the frame's `FrameCost`; a shadow left out for its size is listed; the readout shows charge, work and time; an option sets a limit, to show a refusal |
| `crates/effects/tests/allowance.rs` | rewritten: `one_backdrop_region_by_default`, `the_front_most_are_kept`, `a_backdrop_counts_as_an_effect`, `counts_divide_as_by_hand`, `named_counts_divide_as_by_hand`; adjusted: `transform_capture_and_renderer_fall_back`, `shares_never_sum_past_an_allowance` with `check_shares` |
| `spinext-timing`, `cards/play/allowance.rs` | `the_hidden_make_room_for_the_glass` makes the glass fall back by a caller's limit, not by `limits.backdrops` |

**Protected.** design/022 is approved text: only its status line changes, to name this amendment, and the parts under "Amends" are read as amended. The tests above were written before the code they test and are protected by design/003; approval covers the changes listed. No golden changes: the `cards` scene has one frosted panel, drawn before and after. `SPEC.md` and `COUNTERS.md` are not touched.

## Portability notes

- **Core-portable:** the three records and their carriage; they name no kind. **Prototype-only:** all else. **Forma:** unaffected; nothing here is inside a renderer.
- **Assumed of Metal (D-103):** a command buffer's start and end times cost nothing to read. Vulkan needs timestamp queries, which not every device has; the report then carries no time and says so (OQ-93). Charges and refusals need no GPU.

## Steps

Each waits for the one before. Sizes are estimates, in lines of source and of tests.

| Step | What | Size |
|---|---|---|
| c1 | `shapeland-effects`: records, `CostLimits`, `decide`, who is told; tests written first | 300; 400 |
| c2 | `spinext-effects`: charges in entries, `Size`, times with a frame number and without a wait | 150; 150 |
| c3 | the demo: readout, the option, the tests of `cards` | 150; 150 |
| c4 | memory: the device-refusal path, tested with a renderer made to refuse | 150; 200 |

## Testing plan

- **No built-in refusal:** random scenes with no caller limit and bytes to spare draw every honoured effect within depth.
- **From the scene alone:** `decide` gives equal lists for equal scenes whatever is kept; asking ahead equals the frame; a panel grown and shrunk through a limit is refused and restored at the same size.
- **Never quiet:** every node drawn as a fallback, for any reason but a small sigma, is in the same frame's list, with figures that agree with a recount by hand, over random scenes.
- **Who is told:** with named limits a session's report is unchanged by any change in a sibling; no embedded session receives a time.
- **Charge against work:** on a miss the counters of design/022 (passes, fragment tiles, bytes) equal the charge; on a hit the work is 0. P8 of design/022 runs with limits switched on and off in its sequences.
- **Memory:** with a renderer that refuses the n-th allocation, the frame is drawn, the effect listed and the limit lowered; the frame is byte-equal to the same scene under that limit from the start.

## Alternatives considered

- **A budget in time** (so many ms a frame for frosted panels, turned into area by a measured rate): the rate is one device's and moves by half again with content; a wrong rate gives a client a wrong picture.
- **A budget in area, built in** (the study's pick): decidable, but its number is a time in disguise. Kept as a limit a caller may set, where the number is the caller's.
- **A hint per device** (a table of rates by GPU, or a probe at start, from which limits follow): one GPU is measured; a table goes stale; a probe at start reads one speed step. Measured times give the layer above the same knowledge from real frames. A hint could be added later as a report, never as a limit.
- **Keep the counts and report them:** honest, but four small chips are still refused where one full-screen panel is not.
- **Lower the quality to fit** (a smaller sigma, a coarser scale, a kept picture shown late): a quietly different picture; stale reuse is excluded by D-107.
- **An error in place of a list** for a caller's limit: a frame not drawn in the middle of an animation (Q2).
- **Report nothing** (Q6 as approved): the layer above could not do the job D-152 gives it.

## What approval covers

This design with its picks; sections 1 to 6 as the amendment to design/022; the changes of section 7, with the listed tests and the one status line; steps c1 to c4 in order. Not covered: any change to goldens, `SPEC.md`, `COUNTERS.md`, a renderer or its traits (a step that needs one stops); a session layer that delivers the events (the rules are built and tested as pure logic); sharing second renders.

## Open questions introduced

- **OQ-93 — Measured time on Vulkan:** which devices give it, at what delay, and what is reported without it.
- **OQ-94 — Which effect goes first under a limit:** the front-most kept, or an order the caller names.

## Questions for the owner

- **Q1. The other counts.** D-152 speaks of frosted panels; 16 effects a display and depth 4 are rules of the same kind. (a) The 16 goes; depth stays and is reported (pick): a scene with 200 blurred nodes runs 200 nodes' passes unless someone above limits it; chains stay at most 4 deep. (b) The 16 stays as a default the root may change, reported: safer by default, still a number that fits one device. (c) Depth goes too: memory alone bounds a chain.
- **Q2. Over a caller's limit.** (a) The frame is drawn with the fallback, and the list comes with it (pick): a client held to a limit sees its panel unfrosted and is told in that frame. (b) The frame is refused with an error and the last one stays: never a changed picture, but an animation freezes.
- **Q3. Who gets measured time.** (a) The root session only (pick): an embedded app cannot time what lies beneath its panel; it has charges, not times. (b) Every session, for its own effects: simpler for apps, and a channel about other sessions' content. (c) Nobody outside a debug build: the layer above works from charges alone.
- **Q4. The device refuses memory in mid-frame.** (a) That effect falls back, the byte limit is lowered, the root is told (pick): a picture every frame; one more path to build and test (step c4). (b) As today: the frame fails with a message and the last picture stays until the caller reacts: nothing to build, a frozen display meanwhile.

## Not known

- Whether a device's refusal can be met cleanly at every allocation the effects make [I: not built]; the delay of a measured time, in frames, on any device; any of these times on a phone GPU.
- Whether a layer above can use charge and time well enough to keep frames on time: no such layer exists yet.
