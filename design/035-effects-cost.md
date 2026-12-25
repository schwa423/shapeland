# 035 — Effects: cost is reported, not limited
Status: Approved (2026-12-24, D-155), each question as its option (a)
Amends: [design/022](022-effects.md): section 1 ("Allowances", "The fallback is the server's"), the last paragraph of section 4, section 6 ("Allowance", "Fallback"), "within depth, count and bytes" in section 7, "hence a constant count" in section 8, Q5, Q6, and what steps e1 and e8 decide. Basis: D-152. Answers OQ-54 in part. Figures: [research/spinext-backdrop-limit.md](../research/spinext-backdrop-limit.md).

## Summary

**The effects code draws every effect it is asked to draw. No count, and no figure of time or area inside it, replaces an effect with its fallback. Before a frame is rendered it says what each effect costs, in figures that follow from the scene alone, and lists every effect it does not draw, with the reason. After the frame, what was in fact made and the GPU time of each frosted panel go to the display's owner only. A caller may set limits in the same figures, on itself or on a session it embeds. One built-in limit remains, on memory: 6 display areas of bytes. It still refuses a second, fourth or fifth full-screen frosted panel, depending on the blur (section 4), and says so in the list.**

## Terms

- **Fallback** (design/022): an effect's unmodified input drawn in its place; for a frosted panel, its content over the sharp backdrop; for a shadow, nothing. **Refusal**: the decision that an effect falls back.
- **Frosted panel**: a node with `BackdropBlur`. **Second render**: what lies beneath it, rendered again to be blurred.
- **Charge**: what an effect costs if nothing kept can be reused, from the scene alone, in three figures. **Area drawn again**: pixels rendered a second time (a frosted panel's region grown by the blur's reach; a `Blur`'s kept input; a path shadow's raster; 0 for a closed-form shadow). **Passes**: m + 3 for a `Blur` or a frosted panel, 0 for a shadow, since all shadows remade in a frame share theirs. A second render counts as one pass though it is a whole render of its own (about 21 GPU dispatches). **Bytes**: the images an effect keeps.
- **Work**: the same three for what a frame in fact made; all 0 when everything kept was reused. **Scratch**: memory used between an effect's passes and free after them. **Display area**: a display's pixels at four bytes each.
- **Root session**: the one that holds the display. **Embedder**: a session that shows another in a viewport.
- Marks: [R] read in the source; [C] computed here; [I] inferred; ° a threshold; "today" is the code as built.

## Context

Today a display draws 16 effects and 1 frosted panel; the rest fall back, and nobody is told (Q6 of design/022). The 1 comes from a time on one GPU: a quarter of 3840 × 2160 costs 1.79 ms for its second render. On that same GPU a megapixel costs 0.56 to 0.81 ms by content and display size, and a strip with 1.45 to 1.8 times a sixteenth's area costs the same as it. So neither a count nor an area is a time, and a time is true of one device. The layer above knows what it wants on screen and which device it is on; the effects code knows what the request costs. Each says its part.

## Goals / Non-goals

Goals: every place where cost changes a picture, settled; the report; a caller's limits, also on embedded sessions; memory; a growing panel; the code and tests that change. Non-goals: making effects cheaper (OQ-98); what happens when the device itself refuses memory (OQ-97); a session layer that delivers reports; the gates and grants of design/022 section 6, which are about trust and stand; any change to `SPEC.md`, a kernel or the `Renderer` traits.

## Design

### 1. Every place where cost changes a picture today, and what becomes of it

| Today [R] | Where | Becomes |
|---|---|---|
| 1 frosted panel a display (4° in design/022) | `Limits::backdrops`, `decide` | **gone**: every one is drawn. An embedded session still has none unless its embedder names a number, which is a grant and not a cost rule |
| 16 effects a display | `Limits::effects`, `decide` | **gone as a built-in** (Q1): it stood for a pass count; passes are reported, and a caller may limit them |
| 6° display areas of bytes | `Limits::display_areas` | **stays**, with a fairer charge (section 4, Q4); a refusal is listed |
| Depth 4° across sessions | `Reason::Depth` | stays, a stated limit of the API; now listed (Q1) |
| A sigma whose passes would read over 256 texels on an axis; an image larger than the renderer holds, or placed beyond its range | `Blurs` (`is_in_reach`, `validate`), told as `Reason::Transform`; `shadow.rs` (`is_within_limits`), told to nobody | stay, since the mechanism cannot do it; listed under a reason of their own, `Size` |
| A transform not honoured; a capture without effects; a renderer with no image item | `decide` | not cost, unchanged; in the same list |
| A sigma under 0.3° texel, drawn as the input | `draws_input` | unchanged and not listed: below what can be seen, and in the contract |
| Kept images of effects not drawn, let go to make room | `make_room` | unchanged: it changes time, never a picture |
| e1's rule (a path shadow over 0.5 ms° may not animate) and e8's (1 panel if a quarter costs over 1 ms°) | design/022, Steps | **struck**: times on one GPU. Only e8's is in code, as the 1 above |

"Fixed-cost kernels only" (section 6) stays: it is about what time may reveal, not about load. design/025 sized its 64° sets a frame on 16 effects; past 64 renders a frame, a render waits for a set, as that design says once built (today a render waits from the third on).

### 2. What is reported, when, to whom

| | Charge | Refusals | Work and measured GPU time |
|---|---|---|---|
| What | a node: area drawn again, passes, bytes; and what is left under each limit | a node; a reason (`Memory`, `Limit(which)`, `Depth`, `Size`, `Transform`, `Capture`, `Renderer`); what it needed; what was left | a frame number; a node and its session, for a second or fragment render and for a blur; for shadows and copies, a kind only; the three figures; seconds |
| Known | before the frame is rendered | before the frame is rendered | work when the frame is built; time when the GPU has finished, with a later frame, never waited for [I: one to three frames] |
| To | the node's session; an embedder gets each viewport's sums | the node's session; an embedder gets counts by reason, not its child's nodes | **the root session only** (Q3) |

- **Why work and time go to the root only.** A frosted panel kept from the last frame makes nothing, so its work, and less exactly its time, says whether the content beneath, perhaps another session's, changed. The root may pass on what it chooses: each figure names its session, and the scene given to `decide` says which sessions embed which, so the compositor can sort them by client. Shadows and copies cannot be sorted so, since clients share a pass; their work can, and a share of the time by area is the root's estimate.
- **What a client still learns of others.** Its charge is in device pixels, cut by the clips above it; depth counts effects above it. So with limits named for it that fit within its embedder's, it learns where and at what scale it is shown and how many effects enclose it, and nothing else. Where a share is unnamed it also learns how much the others use.
- **Asking ahead.** The charge and the refusals are `decide` itself, a pure function. Asked of a scene not yet shown (the last frame of an animation), it gives what that frame will: for the root always; for an embedded session if the scale, the clips and the limits above it stay as they are. No GPU is touched.
- **What a time cannot tell apart.** (1) Shadows remade in one frame share a pass an atlas page: one time for all [R]. (2) A second render also rasterizes whatever fills were waiting, the panel's or not [R]. (3) What an effect does to the frame's own render: its image is dearer to draw than a colour (15 to 17% over a whole surface) and may hide content. (4) The GPU's speed step: one probe read 255 to 679 µs within one run. Times come beside the work, so the layer above can fit a rule of its own to its own device.
- **One addition to a renderer crate.** A second render's time is today read only by test code. `spinext-metal` gains one call that gives a finished image render's GPU time without waiting: no kernel, no trait, no change to what is drawn.

### 3. A caller's limits, and embedded sessions

- **Units:** only the charge's: area drawn again a frame, passes a frame, bytes; and on a viewport a number of frosted panels, 0 unless named. All follow from the scene alone, so a refusal never depends on what happens to be kept or on a clock (design/022's rule for every fallback). There is no limit in time anywhere.
- **On itself:** the root may set area and passes on its display. Unset, only the bytes limit it.
- **On a client it does not trust:** an embedder names limits on the viewport. A named limit is a most, never more than the embedder has left. **Unnamed: a part of what the embedder has left, divided as bytes are today**; no limit only where the embedder has none. So a client held to 10 passes cannot shed the limit by embedding a session of its own.
- **Over a limit** the front-most are served first, an enclosing effect before what is inside it; one that does not fit does not stop a smaller one behind it. The rest fall back and are listed with that frame (Q2). All of this is `decide` as built, with passes and area divided as counts and bytes are now.
- **How a client learns:** the rule for the session layer is that limits reach a client before the first frame they apply to; after that, what is left comes with each charge.
- **Errors, not lists,** stay for what is wrong in any frame: a `BackdropBlur` without a clip, or inside another effect.

### 4. Memory, the one built-in limit

Decided before rendering, from the charge: an effect that does not fit falls back in that frame, from the outside in, and is listed as `Memory`. On screen: the whole frame, with that effect's fallback.

**The charge today is too high.** Each effect is charged a scratch of its own, though one scratch serves them all in turn and the code holds only the largest [R]. A full-screen panel's scratch is 0.7 to 2 display areas, so today's limit refuses where memory would do. **Proposed:** each session is charged its effects' kept images and one scratch, the largest its own drawn effects need: an effect served after others is charged its images and only what its scratch adds to the largest before it. So the scratch counts within a session's need, its share and its named limit, the sum is never under what is held, and a session's large effect costs only itself. The table is for one session.

Full-screen frosted panels alone that fit in 6 display areas [C, from `blur_charge`; 3840 × 2160, and 1920 × 1080 within one]:

| Sigma, px | 4 | 8 | 20 | 40 |
|---|---|---|---|---|
| Kept images a panel; scratch, in display areas | 2.02; 2.03 | 1.29; 1.03 | 1.12; 0.76 | 1.22; 0.82 |
| Panels, each charged its own scratch (today) | 1 | 2 | 3 | 2 |
| Panels, scratch charged once a session (proposed) | 1 | 3 | 4 | 4 |

- At sigma 4 a second panel misses by 0.03 of an area. A panel over a quarter of the display is charged about a quarter of these figures.
- **On a 7680 × 4320 display a full-screen frosted panel is always refused, as `Size`:** its input passes the renderer's 2^25 texels an image. Listed, not hidden; lifting it belongs to the image item.
- **If the device itself refuses an allocation within the stated bytes, the renderer panics today, at every allocation the effects make** [R: image pool, scratch, pass tables]. That is loud, not hidden. Turning it into an error the layer above can act on needs a renderer design of its own, after design/030, which sets allocation failures aside (OQ-97).

### 5. A panel that grows

- **No caller limit:** every frame is drawn in full. A resize reuses nothing, so each frame's work is its charge, and the charge of the last frame, asked ahead, is the dearest. Frames may come late: the layer above weighs that, with the times of the frames before.
- **Under a limit, or at the bytes:** at some size the panel, or one behind it, changes to its fallback in one frame. It is listed in that frame; what is left shrank in the frames before; asking ahead tells it before the first frame. Nothing of the past is used, so it returns at the same size on the way back.
- **Not solved:** which panel goes. A growing front panel can put out one behind it, and by the rule above bring a smaller one back (OQ-96).

## Portability notes

- **Core-portable:** nothing new. The records (`NodeCost`, `Refusal`, `CostLimits`, `FrameCost`) are in `shapeland-effects`, prototype-only; the session layer's design decides what crosses to the core. **Forma:** unaffected. **Assumed of Metal (D-103):** a command buffer's start and end times cost nothing to read. Vulkan needs timestamp queries, which not every device has; the report then carries no time and says so (OQ-95). Charges and refusals need no GPU.

## Steps

| Step (each waits for the one before; Appendix A names the files) | What | Lines of source; of tests (estimates) |
|---|---|---|
| c1 | `shapeland-effects`: the records, limits in `decide`, the scratch charged once a session, who is told; tests first | 300; 400 |
| c2 | `spinext-effects`: charges in entries, `Size`, times with node and frame and without a wait; the one call in `spinext-metal` | 180; 150 |
| c3 | the demo: the readout shows charge, work and time; an option sets a limit; the tests of `cards` | 150; 150 |

## Testing plan

- **No built-in refusal:** random scenes with no caller limit and bytes to spare draw every honoured effect within depth. **From the scene alone:** `decide` gives equal lists for equal scenes whatever is kept; a panel grown and shrunk through a limit is refused and restored at the same size.
- **Never quiet:** every node drawn as a fallback, for any reason but a small sigma, is in the same frame's list, with figures that agree with a recount by hand, over random scenes.
- **Who is told:** a session's whole report is unchanged by any change beneath its frosted panel; with named limits and the embedder's side held fixed, by any change in a sibling. No embedded session receives work or a time.
- **No escape:** a session under a limited one, naming nothing, never draws more than its embedder has left. **Charge against work:** on a miss the counters of design/022 (passes, fragment tiles, bytes) equal the charge; on a hit the work is 0; bytes held pass the charge only by the rounding to 16 texels, and scratch beyond the one charged is kept only while there is room. P8 of design/022 runs with limits switched on and off.

## Alternatives considered

- **A budget in time** (so many ms a frame for frosted panels, turned into area by a measured rate): the rate is one device's and moves by half again with content; a wrong rate gives a client a wrong picture.
- **A budget in area, built in** (the study's pick): decidable, but its number is a time in disguise. Kept as a limit a caller may set, where the number is the caller's.
- **A hint per device** (a table of rates by GPU, or a probe at start, from which limits follow): one GPU is measured; a table goes stale; a probe at start reads one speed step. Measured times give the layer above the same knowledge from real frames. A hint could be added later as a report, never as a limit.
- **Keep the counts and report them:** honest, but four small chips are still refused where one full-screen panel is not.
- **Lower the quality to fit** (a smaller sigma, a coarser scale, a kept picture shown late): a quietly different picture; stale reuse is excluded by D-107.

## What approval covers

This design with its picks; sections 1 to 5 as the amendment to design/022; the changes of Appendix A, with its tests and the one status line; one call in `spinext-metal` that gives a finished image render's GPU time without waiting; steps c1 to c3 in order. Not covered: any change to goldens, `SPEC.md`, `COUNTERS.md`, a kernel or the `Renderer` traits (a step that needs one stops); a session layer; the device's own refusal of memory.

## Open questions introduced

- **OQ-95 — Measured time on Vulkan:** which devices give it, at what delay, and what is reported without it.
- **OQ-96 — Which effect goes first under a limit:** the front-most served first, or an order the caller names.
- **OQ-97 — The device refuses an allocation:** today a panic in the renderer; an error, and what is on screen then, is a renderer design.
- **OQ-98 — Blurs in batches:** blurs of one nesting depth in one pass and their inputs in one render, as shadows are, so that passes stop growing with the number of nodes.

## Questions for the owner

- **Q1. The other counts.** D-152 speaks of frosted panels; 16 effects a display and depth 4 are rules of the same kind. (a) The 16 goes; depth stays and is listed (pick). The price: 200 small blurred nodes all remade in one frame cost about 40 to 53 ms on the one GPU measured, before any area [C], in some 400 command buffers; at rest, fading or moved by whole pixels they cost nothing. It is a stated debt, whose cure is OQ-98, and until then a caller's limit in passes. (b) The 16 stays as a default the root may change, listed: safer by default; still a number that fits one device, and still draws something other than what was asked. (c) Depth goes too: memory alone bounds a chain.
- **Q2. Over a caller's limit.** (a) The frame is drawn with the fallback, and the list comes with it (pick): a client held to a limit sees its panel unfrosted and is told in that frame. (b) The frame is refused with an error and the last one stays: never a changed picture, but one client's excess freezes a display.
- **Q3. Who gets work and measured time.** (a) The root session only (pick): an embedded app cannot tell when what lies beneath its panel changes; it plans from charges. (b) Every session, for its own effects: simpler for apps, and a channel about other sessions' content. (c) Nobody outside a debug build.
- **Q4. The 6 display areas.** The one built-in number left, and the one a client will meet. (a) 6 stands, with the scratch charged once a session (pick): four full-screen panels at sigma 20 and 40, three at 8, one at 4; 199 MB at 3840 × 2160. (b) 8: a second full-screen panel at any sigma up to 120; 265 MB. (c) No stated number: the device's refusal becomes the limit, which today is a panic (OQ-97).

## Not known

- The delay of a measured time, in frames, on any device; any of these times on a phone GPU; whether Metal, short of memory, returns no buffer or ends the process; whether a layer above can use charge and time well enough to keep frames on time: no such layer exists yet. An error for one client's node ends the whole display's frame today: a matter for the session layer.

## Appendix A. What changes, by name

| File | Change |
|---|---|
| `crates/effects/src/limits.rs` | `Limits::effects` and `Limits::backdrops` go; depth, display areas and least sigma stay |
| `crates/effects/src/allowance.rs`, `regions.rs` | `Share` becomes `CostLimits` (area, passes and bytes, each named or not; frosted panels a plain number); entries carry area, passes, images' bytes and scratch apart; `Reason::Allowance` splits into `Memory` and `Limit(which)`; `Reason::Size` is new; `Decisions` carries charges, refusals with figures, what is left; the root holds no count; the scratch is taken once a session |
| `crates/effects/src/cost.rs` (new) | the records, and who is told what, as a function |
| `spinext-effects`: `blurs.rs`, `backdrop.rs`, `gpu.rs` | entries filled (`Backdrops::second_render` exists); `Size` for reach and image size; `PassTime` gains node and frame; finished times without a wait |
| `spinext-metal` | the one call of section 2 |
| `spinext-timing`: `cards/play.rs`, `cards/shadow.rs`, the demo's readout and options | the player keeps the frame's report; a shadow left out for its size is listed; step c3 |

Tests that change. None is loosened: passes take the place of the count of effects as the amount divided, at one a node in these tests, so order, equal split, slack, names and both divisions by hand keep their assertions.

| File | Tests |
|---|---|
| `crates/effects/tests/allowance.rs` | turned round: `one_backdrop_region_by_default` (all are drawn). Limits named in place of built in: `the_front_most_are_kept`, `a_backdrop_counts_as_an_effect`, `counts_divide_as_by_hand`, `named_counts_divide_as_by_hand`, `the_embedder_is_served_first`, `an_equal_split_with_slack_to_the_front_most`, `named_shares`, `backdrop_regions_pass_by_name`, `what_a_name_does_not_use_goes_to_the_others`, `a_scene_that_fits_is_drawn_whole`. New fields or reasons only: `shadows_spend_bytes_only`, `transform_capture_and_renderer_fall_back`, `shares_never_sum_past_an_allowance` with `check_shares`, `LIMITS` and the helpers that build entries |
| `spinext-effects/tests/common/cases.rs` | `fallbacks_come_and_go` (sets `limits.effects`); `a_fallback_is_no_effect` (`Size` for a sigma out of reach) |
| `spinext-effects/tests/glass/cases.rs`, `glass/mod.rs` | `over_the_limit` (`Reason::Limit`); `a_fallback_is_no_effect`; `charged_and_held_as_a_blur`; `GlassDesk::room_for` and the three tests on it. The GPU suites run the same cases |
| `crates/effects/tests/regions.rs` | only if `blur_charge` is split in two: the same sums |
| `spinext-timing`: `cards/play/allowance.rs`, `tests/cards_shadows.rs` | `the_hidden_make_room_for_the_glass` and `the_hidden_make_room_for_the_drawn` (a caller's limit in place of `limits.backdrops`; the scratch charged once a session); the helper `verdicts` |

**Protected.** design/022 is approved text: only its status line changes, to name this amendment. The tests above were written before the code they test and are protected by design/003; approval covers the changes listed. No golden changes: the golden scenes hold no effect, and `cards`, checked against references, has one frosted panel, one blur and its shadows, far below 16 and within the bytes.
