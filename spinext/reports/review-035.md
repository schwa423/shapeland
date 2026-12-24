# Review of design/035 (effects report their cost)

Reviewed: `design/035-effects-cost.md` at `bda25ef2` (Draft, 154 lines), by `spinext/steps/r035.md`,
against D-152, design/022, 025 and 030, `research/spinext-backdrop-limit.md`, `effects-probe.md`,
`crates/effects`, `spinext-effects`, the `cards` player and the image pool of `spinext-metal`. Reading
and arithmetic only; nothing built, tested or timed. Marks: [R] read, [C] computed here, [I] inferred.
"Line n" is the design's.

## Verdict

**Not ready to put before the owner: 7 must-fix, 9 should-fix, 5 small.** The direction is right, it
follows D-152, and the table of section 1 finds every refusal in the code. The faults are in the
parts added around it:

- the memory path (Q4 (a), step c4) rests on a wrong reading of today's code and cannot be built
  within what approval covers (M1, M2);
- the report gives a client the very thing Q3 keeps from it (M3), and a limited client can escape its
  limits (M4);
- D-152's measured time a panel is not delivered (M5).

All but M1 and M2 are mended by a few sentences. For those two the short way is to take c4 out.

## Must fix

### M1. "Today the frame fails with a message" is wrong: it panics, at every allocation (lines 78, 149)

No allocation the effects make returns an error when the device refuses [R]:

| Allocation | Reached from | On refusal |
|---|---|---|
| Image pool, first or doubled | `Blurs::hold`, `Computed::make`, `Written::make`, by `create_image` | `images.rs`, `grow`: `expect("an image pool's buffer")` |
| Scratch | `MetalPasses::hold_scratch` | `metal.rs`, `private_buffer`: `expect` |
| A pass's table, one a dispatch | `MetalPasses::dispatch` | `metal.rs`, `shared_buffer`: `expect` |
| Growth copy's table; staged words | head of any pass or render on images | `shared_buffer`; `batch.rs`, `Grown::reserve`: `expect` |
| The second render's own tables, keys and pools | `render_to_image` | `renderer.rs`, `batch.rs`: `expect` |
| The cover's raster | `hold_cover` | as any raster: `expect` |

- **The fallback of Q4 (a) can be reached from none of them.** `create_image` returns an error only for
  a bad size or a renderer without images. `Error` has no variant for a refused allocation.
- So c4 needs changes in `spinext-metal`, `Error` in `spinext-core`, and perhaps `SPEC.md`. Lines 23
  and 137 exclude those ("a step that needs one stops"): c4 stops on its first day.
- design/030, approved today, lists "allocation failures" as a non-goal. The design does not say so.
- Q4 (b) as put to the owner ("the frame fails with a message and the last picture stays") does not
  exist. The choice he is offered is not the real one.

**Proposed:** cut section 5 item 2, step c4 and its test. Say: "If the device refuses an allocation
within the stated bytes, the renderer panics today [R]. That is loud, not hidden, and needs a renderer
design of its own (a new open question), after design/030." Reword or drop Q4.

### M2. Q4 (a)'s mechanism contradicts the design's own test (lines 78, 123)

For whoever designs it later; it also shows c4 is not 150 lines.

- **Which effect goes.** The text drops the effect whose allocation failed. The test wants the frame
  equal to "the same scene under that limit from the start", which keeps the front-most. The player
  makes the glass panel, the front-most, last [R, `play.rs`, `build_with`]. If its allocation fails, one
  rule drops the glass and the other drops something behind it.
- **It is too late to change one effect.** `Blurs::frame` fixes regions and damage of all plans and
  moves every record forward before its first allocation (`plan`, `advance`) [R].
- **Letting go of kept images frees no device memory.** The pool never shrinks, and a released range is
  free only once the GPU is done with it (`Ranges::take`) [R]. A growth holds the old pool beside one of
  twice the size, so the pool can hold about three times what is needed [C].
- **"What was held at that moment"** is neither the charge nor the pool's size, so the lowered limit
  has no defined relation to what the device refused.

A form that would hold: end the frame as any error does, lower the limit, `decide` again, and make the
whole frame anew.

### M3. `Work` tells a client what Q3 keeps from it (lines 46-53, 72, 121)

- Line 50 gives charge **and work** to the node's session. Line 53 keeps time from it because "a frosted
  panel kept from the last frame costs nothing, so its time says whether the content beneath, perhaps
  another session's, changed".
- Work is 0 on a hit (line 13). It says the same thing, exactly, with no noise. With a granted backdrop
  a client reads each change beneath its panel, and roughly how large.
- An embedder's sums, if they hold work, tell it when a child's content changes.

**Proposed:** charge, `left` and refusals to the node's session; **work and time to the root only.** Add
to the test at line 121: a session's whole report is unchanged by any change beneath its panel.

The claim "what a client is told follows from its own scene and those numbers alone" (line 72) is false
in four more ways [R]:

1. The charge is in device pixels, cut by every clip above and by the display: it tells scale and how
   much shows.
2. `Depth` counts effects of sessions above.
3. `divide` gives `named.min(need).min(left)`: where names and the embedder's use do not all fit, a
   child's part depends on the embedder and on named siblings in front.
4. `MemoryLowered` lowers what everyone holds.

**Proposed:** "With named limits that fit together, a client learns of others only where and at what
scale it is shown, and how many effects enclose it." The test then holds the embedder's side fixed.

### M4. A limited client escapes by embedding a session (line 70)

"Unnamed: no limit in area or passes." Take a client held to 10 passes that embeds a second session of
its own and names nothing. That session has no limit in passes or area. Line 70 bounds only the
*named* ones by what the embedder holds.

**Proposed:** "Unnamed: what its embedder has left, divided as bytes are; no limit only where the
embedder has none; no frosted panel." That is `divide` as it stands, for area and passes too. It also
lets the counting tests be kept nearly word for word (M7).

### M5. D-152 asks for the measured time of each panel; the record names no node, and half of it is not to be had (lines 48, 54, 93)

- D-152: "it reports what **each frosted panel** costs (the area drawn again, and measured GPU time)".
  Line 48 gives a frame, a kind and seconds: with three panels, no telling whose.
- It can be told. Each blur and each second render is a command buffer of its own [R, `gpu.rs`]. Only
  shadows and copies are shared.
- **The second render, the dear part, has no time outside tests.** `PassKind` leaves it out ("in the
  renderer's own probe"). `ImageRender` holds no time. The probe is `spinext-metal`'s `testing` module
  [R]. So c2 needs an addition to a renderer crate, which approval excludes.
- That time can include work that is not the panel's: a render that finds queued fills rasterizes them
  in its own command buffer [R, `RenderTimes`]. Section 2's list of what time cannot tell apart omits it.

**Proposed:** add `node` for second or fragment render and blur; add to what approval covers "one call in
`spinext-metal` that gives a finished image render's GPU time without waiting; no kernel, no trait";
add the queued fills to the list.

### M6. The limit that remains still refuses a few full-screen panels; the owner is not told (lines 7, 33, 77)

The Summary reads as if frosted panels were now unlimited. By `blur_charge`, full-screen panels alone
that fit in 6 display areas [C]:

| Display | Sigma 4 | 8 | 20 | 40 |
|---|---|---|---|---|
| 3840 × 2160 | 1 (4.05 areas each) | 2 (2.32) | 3 (1.88) | 2 (2.04) |
| 1920 × 1080 | 1 (4.09) | 2 (2.39) | 2 (2.07) | 2 (2.45) |

- **The refusal is often not one of memory.** Each effect is charged its own scratch, though one scratch
  serves all in turn [R, `Blurs::frame`: the largest, not the sum]. Images alone are 1.1 to 2.0 areas a
  panel. D-152 keeps memory as a hard limit; this refuses where memory would do.
- **On a 7680 × 4320 display a full-screen frosted panel is always refused as `Size`** [C]: its input
  passes the renderer's 2^25 texels at any sigma that counts.

**Proposed:** put these figures in section 5, and either charge the scratch once (the largest among those
drawn) or say why not. Ask the owner whether 6 stands: it is the one built-in number left, and the one he
will meet.

### M7. The list of tests is far from complete, and approval covers only the listed ones (lines 95-98, 137)

Also broken by the change [R]:

| File | Tests |
|---|---|
| `crates/effects/tests/allowance.rs` | `the_embedder_is_served_first`, `an_equal_split_with_slack_to_the_front_most`, `named_shares`, `backdrop_regions_pass_by_name` (its first case has 4 as the display's), `what_a_name_does_not_use_goes_to_the_others`, `a_scene_that_fits_is_drawn_whole` (reads 16), `shadows_spend_bytes_only` (a shadow now has area and passes); `LIMITS` and the helpers that build entries |
| `spinext-effects/tests/common/cases.rs` | `fallbacks_come_and_go` (sets `limits.effects`), `a_fallback_is_no_effect` (expects `Reason::Transform` for a sigma that is now `Size`) |
| `spinext-effects/tests/glass/cases.rs`, `glass/mod.rs` | `over_the_limit` (expects `Reason::Allowance`), `a_fallback_is_no_effect` ("no effects"), `GlassDesk::room_for` (sets `limits.backdrops`; three tests use it). The GPU suites run the same cases |
| `spinext-timing/tests/cards_shadows.rs` | the helper `verdicts` builds a `ShadowEntry` |

**None need be loosened.** With M4's wording `passes` takes the place of `effects` as the amount divided,
at one a node in these tests. Order, equal split, slack, names and both by-hand divisions keep their
assertions. `one_backdrop_region_by_default` turns round: all are drawn by default. Say that, so that
"rewritten" is not open-ended.

## Should fix

- **S1. 200 blurred nodes: give the figure (line 146).** See "Question 3". As written, Q1 (a) names the
  case and not its price.
- **S2. Charge of a shadow is not defined (line 13).** `ShadowEntry` is to carry passes, but passes are
  defined only for blurs, and all shadows of a frame share one pass. Say 0 passes and 0 area for a
  closed-form shadow, or a sum over shadows becomes a count again.
- **S3. "The core names no effect kind and still does not" (line 58)** stands two lines above
  `CostLimits { .., backdrops }`. Keep the records in `shapeland-effects`; let the session layer's design
  move them.
- **S4. `backdrops: Option<_>` means "no limit" on the display and "none" on a viewport.** Use a plain
  number on a viewport. It is also unclear which other fields may be absent, and whether the display's
  bytes are in `CostLimits` or in `Limits::display_areas`.
- **S5. `Capture` is missing from the reasons (line 48)** though line 37 says it is listed. "Every node
  drawn as a fallback is in the list" (line 120) fails for it.
- **S6. Work is not known "before the frame is rendered" (line 49).** Records advance node by node between
  the effects' own GPU submissions; for a panel after what is beneath is composed [R]. Only the charge is
  known ahead.
- **S7. "Gets what that frame would give" (line 52) holds for the root only.** For an embedded client the
  charge depends on the scale and clips above and, unnamed, on its siblings. Say what is held fixed.
- **S8. "Amends" is incomplete.** design/022 also says "within depth, count and bytes" (section 7, tier
  1) and "hence a constant count" (section 8, its answer for tilers). design/025 sizes its 64° sets a
  frame on "16 effects a display"; without the 16, a frame can pass 64 renders.
- **S9. Front-most is not strict (lines 71, 84).** One that does not fit does not stop a smaller one behind
  it [R, `serve`]. A growing panel may thus also bring one back. "As today" is right; the reader needs
  the sentence.

## Small

- Line 19: 1.6 to 1.8 is the meadow's; on the text page the strip has 1.45 times the area [C]. "By
  content" is by content and display size.
- Line 13: "passes" undercounts a second render, which is a whole renderer frame (about 21 dispatches
  with nothing to rasterize [R, `dispatch-cost.md`, Tiger's pan]).
- Line 35: a shadow is also left out for a place beyond the paint's range (`MAX_PAINT_ORIGIN`).
- Line 50: refusals go to "whoever set the limit" with node names. An embedder should get sums, not its
  child's nodes.
- Line 73: an error for one client's node ends the whole display's frame. Not cost, but odd beside
  clients one does not trust; a line for the session layer.

## The brief's eight questions

1. **Every place found?** Yes, for the code: `decide`, `is_in_reach` and `validate`, `is_within_limits`,
   `draws_input`, `make_room`. The player and the demo add no limit of their own. Missing are the
   consequences (M6), `Capture` in the reasons (S5) and the stale lines of design/022 (S8).
2. **More than D-152 asked?** Yes. It can lose c4 and `MemoryLowered`, the core-portable records, and the
   event at linking (no session layer exists to send it), and leave no silent refusal: charges, the
   refusal list with `Size`, limits in `decide`, the times and the readout are enough. Asking ahead costs
   nothing, since it is `decide` itself. Passes as a unit stay, because the 16 goes.
3. **Passes without the 16.** D-84 speaks of fills, paths and segments, so its letter is not broken; its
   sense is. design/022 made it a rule for shadows and met it; blurs do not meet it.
   - 200 small blurred nodes, all remade in a frame, one GPU [C]: 200 × 0.17 to 0.22 ms fixed (the
     study's `F`, wall time) is 34 to 44 ms, plus up to 6 to 9 ms of blur passes (30 to 45 µs each,
     measured at 512 × 384): **about 40 to 53 ms before any area.** At 512 × 384 of text each (346 µs):
     69 ms.
   - About 4,600 to 5,200 dispatches in 400 command buffers. 200 shadows take one dispatch.
   - Each image render takes one of two frame slots; design/025's cure is not in the renderer. So the CPU
     waits for the GPU at nearly each one [I].
   - At rest, fading, or moved by whole pixels with nothing new in view: 0.

   Sound only as a stated debt. A count of 16 hides the cost by drawing something else. The cure is to
   batch: blurs of one nesting depth in one pass, as shadows are (a table already takes many rects, with
   one set of weights), and their inputs in one render. Name it as an open question.
4. **Q4 (a) reachable?** From nowhere (M1).
5. **"With named limits nothing leaks"?** Not true (M3).
6. **"No golden changes"?** True by reading, but give the full reason: the golden scenes hold no effect,
   and `cards`, checked against references, has one frosted panel, one blur and shadows: far below 16,
   and within the bytes.
7. **Tests?** Incomplete; none need be loosened (M7).
8. **One sitting?** Yes, about 3,100 words, but dense. Cut section 3's code block, c4 with item 2 of
   section 5, and the last two alternatives. Section 7 can be an appendix. That leaves three questions
   and room for M6's.

## The design's four questions

- **Q1: agree with (a),** with the figure above in the text and batching as an open question. (b) keeps
  the refusal D-152 turned down; (c) buys nothing anyone needs.
- **Q2: agree with (a).** The limit is the embedder's choice, the client is told in the same frame, and an
  error would let one client's excess freeze a display.
- **Q3: agree with (a),** but only if work goes the same way (M3); otherwise the pick protects nothing.
- **Q4: disagree with (a).** Leave it out, say that today it panics, and give it to a renderer design. (b)
  as worded is not today's behaviour.

## Checked and found right

- The figures of the Context against the study (1.79 ms; 0.56 to 0.81; 255 to 679 µs) and 15 to 17%
  against `images.md`.
- `Backdrops::second_render` exists and is the charge's area; m + 3 passes a miss; shadows of a frame in
  one pass.
- Refusals follow from the scene alone in `decide`; a kept panel is charged in full.
- `take_times` waits today, as c2 implies. OQ-95 and OQ-96 clash with nothing (design/034 has
  93 and 94).
- Section 6: with no use of the past, a panel is refused and restored at the same size.

## Not checked

- That Metal in fact returns no buffer when memory is short, rather than failing the command buffer or
  the system ending the process [I: the latter two are likelier on this platform].
- The dispatch count of a small second render: taken from another scene's pan, not counted.

## Second look

At `4b3b35d2`. Reading and arithmetic only. "Line n" is the revised design's.

**Not yet ready: one must-fix, the new scratch rule (line 71), with a two-sentence cure. After that and the
small wording below, ready for the owner.**

### The seven

M1, M2, M4 and M5 are met. M3 is met in the reports, but its claim at line 53 is broken again by the
scratch rule. M6 is met in what the owner is told; its cure is what is wrong below, and my own wording
("charge the scratch once, the largest among those drawn") led there. M7 is met but for one test (below).

**Unnamed shares hold.** Under a limit, `divide` gives an unnamed child at most its need and never more than
its embedder has left, for any amount, and so on down. A client held to 10 passes keeps to 10 with a
session of its own inside, and frosted panels pass only by number. The one way out left is the scratch.

### M8. The scratch taken off the display before the bytes are divided (line 71)

1. **It refuses ordinary blurs in embedded sessions, always.** `divide` never gives a child more than it
   *needs* (`named.min(need)`, `need.min(equal)`) [R]. With scratch out of the need, a child with one
   blur holds exactly that blur's images. "An effect whose scratch alone passes what its session holds is
   refused" then refuses it wherever scratch is more than images. At m = 0 (sigma under 5) that is every
   blur whose output is wider than its input is high [C]:

   | Region, sigma 4 | Images | Scratch | In a session of its own |
   |---|---|---|---|
   | 100 × 40 | 50,400 | 53,856 | refused, with nearly all 6 areas free |
   | 400 × 300 | 1,041,120 | 1,048,416 | refused |
   | 40 × 100 | 50,400 | 42,336 | drawn |

2. **One session can starve the others.** The scratch is taken from all before anyone is served, and no
   limit named for the session covers it. A child named 2 areas can take up to nearly 2 more from its
   embedder and siblings. It does so even if its effect is then refused for its images, since "any effect
   of the scene" counts. This breaks "the embedder is served first" and
   `a_greedy_session_loses_only_its_own`, and makes line 53 and the test of line 107 false: a sibling's
   sigma changes what the others hold.
3. **It is circular.** What a session holds depends on the scratch taken; which scratch counts depends on
   what sessions hold. The text does not say which comes first.

**Proposed, in place of the bold "Proposed" sentences:** "Each session is charged its effects' kept images
and one scratch, the largest its own drawn effects need: an effect served after others is charged its
images and only what its scratch adds to the largest before it. So the scratch counts within a session's
need, its share and its named limit, the sum is never under what is held, and a session's large effect
costs only itself."

- It fits `serve` and `need` as they are: a running largest, and images summed plus the largest. No circle.
- The table and Q4 stay right: they are of one session. Several sessions with effects each pay a scratch, a
  little more than is held, never less.
- Then change "charged once a display" (lines 71, 79, 99, 134, 145, 158) to "once a session".

### Small, wording only

- **Line 108, two clauses would fail as tests** [R]. Images are rounded out to 16 texels, beyond the charge
  (`held_over`); scratch grows by at least a quarter (`grown_scratch`). Say: "bytes held pass the charge only
  by the rounding to 16 texels, and scratch beyond the one charged is kept only while there is room". The
  scratch charged a panel used to hide the rounding; for small chips it is a good part of the images.
- **Lines 7 and 134.** By the table the second, fourth or fifth panel is refused, not "a second or a fourth".
  "Up to four at a wide blur" is so at sigma 20 and 40; at 3840 × 2160 it is 3 at sigma 80 and 2 at 120 [C].
  Q4 (b)'s "at any sigma" holds up to about 240 there, 120 at 1920 × 1080; say "at any sigma up to 120".
- **Line 42.** design/025's sets are not in the renderer yet: today each image render takes one of two slots,
  so the CPU waits long before 64. Add "once built; today a render waits from the third on".
- **Appendix A.** Add `charged_and_held_as_a_blur` (`spinext-effects/tests/glass/cases.rs`; it reads
  `own.effects`), and `crates/effects/tests/regions.rs` if `blur_charge` is split rather than kept as the sum.

### The questions

I now agree with all four picks: Q1 (a) with its price stated; Q2 (a); Q3 (a), which now holds since work goes
the same way; Q4 (a), with the scratch charged once a session.
