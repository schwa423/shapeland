# Both side scrollers, judged once (D-136)

2026-12-23, 13:05 to 13:46 PST. `378bfc0-c1+baselines+app-blocks` against
itself, 8 runs a side; medians below are side A's. M1 Max, 140 W adapter,
high power mode, no drift flagged. Data: `data/app-game`.

Whole frame (`frame_wall`), milliseconds; "GPU" is `gpu_frame`:

| Scene | Size | One frame after another | GPU | Shown at 60 Hz | Shown at 120 Hz | GPU at 120 Hz |
|---|---|---|---|---|---|---|
| New (meadow) | 1920 x 1080 | 2.58 | 2.11 | 6.57 | 6.72 | 4.32 |
| New (meadow) | 3840 x 2160 | 6.84 | 6.21 | 12.47 | 12.94 | 9.89 |
| Old, layers whole | 1920 x 1080 | 2.76 | 2.34 | 6.75 | 6.60 | 4.92 |
| Old, layers whole | 3840 x 2160 | 6.51 | 6.06 | 11.40 | 11.23 | 8.98 |
| Old, layers remade | 1920 x 1080 | 3.84 | 3.24 | 9.57 | 9.24 | 5.99 |
| Old, layers remade | 3840 x 2160 | 8.67 | 8.04 | 13.85 | 14.67 | 11.52 |
| Old, hills | 1920 x 1080 | 2.26 | 1.84 | 5.44 | 6.49 | 4.94 |

- **Frames shown at a steady rate take about twice as long as the same
  frames back to back**, on the GPU and more so on the CPU (0.21 to 1.32
  ms on the meadow). Back to back the machine is kept busy and its clocks
  stay up; between paced frames it idles. That reading is inferred.
- At 1920 x 1080 every scene but the remade layers is under the 8.33 ms
  of a 120 Hz frame. **At 3840 x 2160 none is**, though most are when run
  back to back. All are inside 16.7 ms.
- Paced rows spread widely (quartiles up to 20% apart at 4K): differences
  below about 10% there mean nothing.

From now on regular runs time the new scene only (`game:meadow-*`); the old
one's code stays (D-136).
