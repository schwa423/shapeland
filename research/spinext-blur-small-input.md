# Drawing a blur's input small: charter

Status: running (started 2026-12-23). Findings go below when run.

**Why:** a blur's input is drawn at full size and then halved. That drawing
is over 90% of the GPU time of a remake (rough figures of step e7: 0.55 to
1.07 of 0.58 to 1.15 ms), and the full-size image is most of the memory.
OQ-59 pins the saving, to be looked at once blur works in the demo. It does.

**Questions**

1. Why did step e1 find it too inaccurate, exactly: where strokes cross and
   where shapes meet edge to edge? How large is the error after the blur, by
   sigma and scale, against what an eye can see?
2. What are the ways, and what does each save and break: drawing somewhat
   small and halving the rest; drawing small only where nothing crosses or
   touches; summing coverage in linear form before the fill rule; more
   samples per small pixel; a different rule for judging blurred content?
3. What do Skia, Impeller and others do with a blurred layer's input?
4. What does it ask of retained rasters: a level per scale, a second set of
   rasters, and what that costs beside the time saved when only the strength
   or the place of a blur changes?
5. Which small experiment, with what limit fixed beforehand, would decide?

**Method:** reading, arithmetic, small CPU sums. No build of the workspace,
no GPU, no browser.
