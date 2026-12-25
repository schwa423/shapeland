# Review of design/038 (Spinext behind Shapeland's renderer interface)

Read at `1c191229`; nothing built. "Line n" is the draft's. [C] computed, [I] inferred.

**Verdict:** the direction holds. s1 cannot be built as written; M1 and M2 repair it. s2 and s3 fail on
M3 and M4.

## Must fix

**M1. s1 shows red and blue swapped.** The window's frames are BGRA8: `gpu.rs:77-82` takes the first
non-sRGB format, on Metal `Bgra8Unorm` (wgpu-hal 29.0.4, `metal/adapter.rs:387-388`). Spinext writes
RGBA (`spinext-core/src/target.rs:12`), and the copy converts nothing. Line 156 leaves the swap to the
present pass, which s1 lacks; byte tests miss it. *Add to s1:* "the adapter swaps red and blue for a
BGRA target; test: an RGBA and a BGRA engine agree after `Pixels::to_rgba`."

**M2. The upload s1 borrows is a test's** (lines 74-75, 163; `spinext_tests.rs` on
`spinext-paint-core`). Its size is a constant (32-33, 170), `resize` panics (206-208), and it copies the
whole surface into a new buffer each frame (161-175). `Engine::with_renderer` is `pub(crate)`
(`engine.rs:70`). *Add to s1:* a run-time size, resize, damaged rows only, a public
constructor taking a `Box<dyn PixelRenderer>`. Spinext's `Target` owns its bytes; the trait should
borrow them.

**M3. s2 breaks a test the draft says stays** (lines 212-216). `image_tests.rs:760-763` matches
`SceneItem` with no wildcard, so a path item does not compile. A new `Shape` breaks
`tests/images.rs:674, 734` instead. *Remedy:* name the one-line edit in "What approval covers"
(`spinext-paint-core` has it), or merge that branch first; then `spinext_tests.rs:59` needs an arm.

**M4. Two renderers cannot draw "the same scene"** (lines 119, 141). Each engine issues its own ids;
`tests/images.rs:83, 108-129` must translate them. And a portable scene graph cannot hold a `PathId`
from `crates/render`, which needs wgpu. *Remedy:* an owner above the renderers issues names; a renderer
is told `put_path(id, ..)`, as `put_image` is today; the types live in a graphics-free crate.

**M5. "Refused" has no route** (lines 113, 155). The demo calls `run_frame`, which checks nothing and
returns no error (`engine.rs:145-154`); `Scene::check` knows no coordinate limit; the borrowed adapter
unwraps. Refusing the scene leaves the old picture standing: one large shape freezes a zoom, which Vello
draws. *Remedy:* the crate cuts shapes to the surface, as Spinext's demo does (`demo/clip.rs`); until
then a new `Refusal`. Callers should ask `support()` while building.

## Should fix

**S1. A smaller cut.** `cpu`, `simd` and `metal` share `spinext_core::Renderer`, so s1's `PixelRenderer`
shows `metal` too, for a copy back of 0.07 to 0.11 ms and an upload. `Backend` can wait until the
present pass is measured. Ask approval of s1 to s3 now.

**S2. `Backend` does not fit `Engine`** (lines 76-79). Tests pass their own `FrameLoop`, and `present`
needs a surface (`engine.rs:145, 259`). Make it a type around all three. Missing: counters, blit check,
a skipped present.

**S3. Loss is seen in `present`**, not `frame`, under P1 (`InPlace::try_wait`). Both return it, and the
caller must draw again even when idle.

**S4. Identity is thin.** No release of a path; no fill rule in item or key; no key for unnamed `Fill`
items, which the demo uses. A client that remakes paths each frame reuses nothing. The demo moves by
fractions (`demo.rs:106`), so s2 saves it little [I].

**S5. Figures.** 0.45 to 0.6 ms spans three text units; Glyph is 0.49 to 0.52 (`sort-passes.md:40-42`);
time does not separate it from Line. The zoom and fractional pan figures need the second preparation,
which no step builds; the first gives 2.7 and 66.7 ms (`gpu-transform-g7.md`).

**S6. Forma** is in the tree: `forma/src/renderer/cpu.rs:40-47` takes a byte slice, a channel order and
**one** crop rectangle. It fits if the trait allows correct pixels outside the damage.

## May

- Android: way A already runs through wgpu. Under C, add pre-rotation and a lost *surface*.
- At scale 2 a full upload is 9.8 MB [C].

## Checked and right

Private fields; two images and the copies; `forbid(unsafe_code)`; `metal`'s one target, two slots, no
constructor on a device; P2 not built (no queue hook, no t6 entry). No test found pins the buffer and
device to the hooks. `crates/damage` and `frameloop` can stay as they are. Figures right at source: 12
and 38 µs, 200 and 740 µs, 0.82 and 4.4 ms, 1,167 segments, 7 levels on 0.2%.
