# Where the CPU time of a changing Paris frame goes: a traced run

Build `fe03a13`, `run --trace` at level `stage`, two runs of 31 frames a
block, 2026-12-24, ended 03:41:12 PST, mains power, power mode high; no slice
dropped. `bench-second`, 1280 × 800, `metal` in place, back to back. Medians,
ms; a slice's own time is without the slices inside it. The run comes before
cpu1's savings and cpu2.

| Slice | `zoom` | `crossing-back-in` | `deep-zoom` |
|---|---|---|---|
| **frame** | **25.5** | **19.3** | **7.7** |
| placing the shapes (`place_instances`) | 10.2 | 5.2 | 4.0 |
| the layer's own work at commit (`layer_commit`, own) | 2.9 | 1.4 | under 0.15 |
| handing fills to the renderer (`rasterize_checked_all`, own) | 2.2 | 1.0 | under 0.15 |
| flushes inside it: tables, encoding, settling | 2.8 | 1.7 | under 0.15 |
| resolving the instance list (`resolve`) | 0.4 | 0.4 | 0.4 |
| the render call | 1.4 | 0.7 | 0.1 |
| release | 0.5 | 0.5 | under 0.15 |
| **waiting for the GPU** | **4.8** | **8.1** | **2.9** |

- `assemble` is under 0.15 ms on all three.
- On `crossing-back-in` the CPU waits 8.1 of 19.3 ms, on `zoom` 4.8 of 25.5.
  Work that reaches the GPU sooner shortens the wait; CPU work saved after the
  first batch is sent mostly lengthens it.
- For design/033: F3 is 10.2 ms on `zoom` and 5.2 on `crossing-back-in`; F4 is
  2.9 ms on `zoom` (its limit is 1.5; cpu2's E3 takes a copy out of it and is
  not in this build); F5 is under 0.15 ms.
