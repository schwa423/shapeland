# Glossary

One word for one thing, in designs, code, reports and conversation. An
entry counts once Josh has decided it; until then it is marked
*proposed*. (Started 2026-12-25 at Josh's request.)

**Later:** one pass over the designs, `spinext/SPEC.md`, the code and the
reports that adds the missing entries and brings the wording into line.
Known clashes to settle then: draw / paint / composite / render; image /
picture / texture; raster / coverage; tile / slot / block / chunk.

## Entries

### Render target (Josh, 2026-12-25, D-178)

One block of GPU memory with a finished color for every pixel of the
window, exactly as large as the window. Spinext keeps it from frame to
frame, so a frame redraws only the damaged tiles. "Target" alone is fine
where the word comes several times close together and the meaning is
clear.

Not: framebuffer (often what the display shows), picture, image (that is
what an app gives Spinext to draw with, design/024).

### Window image (Josh, 2026-12-25, D-178)

The image the system lends us to show in the window. Metal calls it a
*drawable*, Vulkan a *swapchain image*. There are several, taken in
turn.

### Draw, copy (Josh, 2026-12-25, D-178)

Spinext **draws** shapes into the render target; the finished pixels are
**copied** from the render target to the window image. On the Mac the
copy is made with a render pass of one triangle, because a window image
takes nothing else by default.

Not: paint, for either.
