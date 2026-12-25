# Glossary

One word for one thing, in designs, code, reports and conversation. An
entry counts once Josh has decided it; until then it is marked
*proposed*. (Started 2026-12-25 at Josh's request.)

**Later:** one pass over the designs, `spinext/SPEC.md`, the code and the
reports that adds the missing entries and brings the wording into line.
Known clashes to settle then: draw / paint / composite / render; image /
picture / texture; raster / coverage; tile / slot / block / chunk.

## Entries

### 1. The memory that Spinext draws into (*proposed*, not decided)

**The thing:** one block of GPU memory with a finished color for every
pixel of the window. Spinext keeps it from frame to frame, so a frame
redraws only the damaged tiles.

| Candidate | For | Against |
|---|---|---|
| **target** (proposed) | already the word in SPEC R6, in design/039 and in the renderer's code; the common term is "render target" | says nothing about being kept |
| framebuffer | widely known; background.md uses it | often means what the display shows, which is the other thing here |
| image | short | already what an app gives Spinext to draw with (design/024) |

**Its neighbour:** the image that macOS lends us to show in the window
(Metal: *drawable*; Vulkan: *swapchain image*). Proposed: **window
image**.

**With them:** Spinext *draws* into the target; the finished pixels are
*copied* from the target to the window image.
