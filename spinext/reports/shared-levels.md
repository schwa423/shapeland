# Sharing straight-edged paths across detail levels (design/027, step s3)

`db264a9` against `cab3b83`, 16 runs a side, blocks `shared-levels` and
`bench-second`, 2026-12-23, ended 18:55:00 PST; mains power, power mode 2.
Tables: `data/sl3-bench`.

| Paris 1280 × 800, `frame_wall`, ms | Before | Sharing | Saved | Predicted saving | Verdict |
|---|---|---|---|---|---|
| `out-seen`: zoom out, shapes seen before | 73.1 | 43.3 | 29.7 | 24 to 31 | drift |
| `in-cold`: zoom in, new shapes | 42.2 | 32.6 | 9.6 | 11 to 17 | established |
| `out-cold`: zoom out, new shapes | 73.7 | 60.2 | 13.5 | 11 to 14 | drift |

- **No row is established slower on `frame_wall` or `frame_cpu`**, on Tiger,
  on Paris's steady zoom or in any `bench-second` block (sharing is off there).
- **`in-cold` saves less than predicted** but passes its limit of 5 ms.
  Its CPU time falls by 15.4 ms while its GPU time rises by 1.8 ms.
- **Two rows are not judged.** The GPU probe beside them moved between the
  builds (design/009's guard, D-45). Their intervals are narrow (0.588 to
  0.600 and 0.809 to 0.824), far from the limits. The group `shared-levels` is
  timed again in the next quiet run; the first row decides the design.
- Not read here yet: `flat_bytes_held` and the flats retired by the cap.
