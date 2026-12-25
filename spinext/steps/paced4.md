# paced4: does a thread woken by the display link start on a fast core?

Our steady-rate timings sleep until the slot, and 88 to 97% of their frames start
on an efficiency core (`research/spinext-paced-frames.md`). A real program is woken
by `CAMetalDisplayLink`. Josh allowed the timing tool's window for this test
(2026-12-24), tonight, once he is done with the Mac.

**Write only, now** (a timing run is on): on `probe-paced`, whatever `app` lacks so
that one run in the window gives, for the meadow at 1920 x 1080 and 120 Hz: the
same frames paced by the display link, paced by the sleep, and back to back; the
core type at each frame's start; `frame_cpu`, `frame_wall` and `gpu_frame` of each;
slots missed; whether the window was visible and frontmost throughout, and the
display awake. Prefer the present blocks and options; add the least. A script that
opens the window through Launch Services, runs 4 runs in under five minutes in
all, closes it, and ends by itself on any failure.

**Rule, fixed before the run:** the display link answers if at most 5% of its
starts are on an efficiency core and its `frame_cpu` is at most 1.5 times back to
back. If it does, our paced rows overstate what a program pays, and the harness
should pace this way. If it reads like the sleep (starts within 10 points), the
sleep is a fair stand-in and stays. Between: reported, nothing changes.
Privacy as in design/009 (D-41): no process name but ours in any table.
