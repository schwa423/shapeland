# Review of i6 (images in `crates/render`)

Reviewed: `crates/render` on `spinext-i6` at `0d87b8a`, against design/024 sections 1 and 8,
D-111, D-130 and `steps/i6.md`. By reading only: nothing was built, run or timed. Vello was
read at the pinned revision `9f56470`, wgpu-core at 29.0.4, kurbo at 0.13.1. Marks: [R] read
at the place cited; [I] inferred from what was read, not run.

## Verdict

**No wrong pixel found, and no damage that misses a changed pixel.** Two faults in the code, both
at the edges: memory that grows while images are written and no frame is submitted, and a circle of
infinite radius that passes the check and never returns. The larger gap is in the tests: the
pixels of an image cut to a shape are not checked, and three wrong versions of the Vello
adapter would pass.

| | Kind | What | Weight |
|---|---|---|---|
| F1 | code | texels written but never submitted pile up | medium |
| F2 | code | an infinite or huge circle passes `check`, then exhausts memory | low |
| T1 | test | a circle drawn as its bounding box passes | medium |
| T2 | test | a clip that is never popped passes | medium |
| T3 | test | a `drop_image` that frees nothing passes | low |
| T4 | test | a Vello type in the `Renderer` trait passes | low |

## Faults in the code

### F1. Writes without a submitted frame hold memory until the next submit

`write_texels` calls `Queue::write_texture`. wgpu makes a staging buffer for each call and keeps
it in `PendingWrites::temp_resources`; only `pre_submit`, called from a queue submit, takes them
out [R, wgpu-core `device/queue.rs`, `consume`, `pre_submit`]. The texture is held likewise by
`insert_texture`. `write_image` never submits, and `EngineOps::submit` submits only if an encoder
was made [R, `engine.rs`].

**Input.** A 1920 × 1080 colour image that is held but not visible (outside the scene, or the
window occluded). Each frame: `write_image(id, bytes)`, then `run_scene` with `Damage::EMPTY`,
which is the right damage. After the first such frame there is no blit and no render, so no encoder
and no submit. Each frame keeps 8.3 MB: about 500 MB a second at 60 a second. The same without
`run_scene` at all: 100 writes of a 4096 × 4096 image hold 6.4 GB.

`present` does submit, so the demo's loop is safe while its window shows. It returns before its
submit when the surface is occluded or timed out [R, `Engine::present`], so an occluded window
is not. Creating and releasing images with no frame between holds the textures the same way.

It ends at the next submit, so it is not a lasting leak. The memory scope around the write turns the
end into an `ImageError::Size` and not a panic, but only once memory is gone. One way out: submit
an empty list after a write when no frame has been submitted since the last one, or after some
number of pending bytes.

### F2. A circle of infinite radius passes the check and does not return

`ImageItem::check` looks at the source, m, origin, opacity, colour and support, not at the shape
[R, `scene_image.rs`]. `draw_image` then calls `Circle::to_path(0.1)`. kurbo makes
n = ceil((1.1163 · radius / 0.1)^(1/6)) segments and collects them in a list [R, kurbo
`circle.rs`, `path_elements`, `to_path`]. For an infinite radius n is the largest `usize`.

**Input.** A held 12 × 9 colour image at (10, 7) with `shape: Some(Shape::Circle { cx: 14.0,
cy: 12.0, radius: f64::INFINITY })`. `check` gives `Ok`, `bounds` is the whole footprint, so the
item is drawn, and the path grows until memory ends. A finite radius of 1e50 already asks for some
3 · 10^8 segments [I].

A `Fill` with such a circle did the same before this step, so the cause is older. It is listed
because `check` is new and says whether a renderer can draw the scene. Not-a-number is harmless:
see "Found sound".

## Tests that would pass if the code were wrong

### T1. A circle drawn as its bounding box

`an_image_with_a_shape_equals_a_full_redraw` compares a partial redraw with a full one from the
same code, so an error in both passes. The only test that looks at a shaped item's texels,
`a_shape_cuts_the_footprint_and_never_widens_it`, uses a circle that covers the whole footprint
and a rectangle on whole pixels.

**Wrong code that passes** [I]: in `draw_image`, `Some(Shape::Circle { .. }) => false`. The image
is then drawn over `shown`, the circle's bounding box and a pixel more, the same in both engines,
and each step still changes the picture. A rectangle with fractional edges rounded outward, with no
partly covered edge pixels, passes too.

**Test that would see it.** An opaque image at (61, 47) with a circle of centre (90, 70) and
radius 10: pixel (90, 70) is its texel, and pixel (81, 61), inside the bounding box and 12 pixels
from the centre, is the background. For a rectangle from x = 65.5: pixel 65 lies strictly between
the background and the texel where the two differ.

### T2. A clip that is never popped

**Wrong code that passes** [I]: delete `self.scene.pop_clip_path()`. Everything after a shaped
image is then cut to its shape. `between` does draw a disc after it, but both engines cut the disc
alike. The direct test has a single item. Vello allows clips to be left pushed, and `Scene::reset`
clears them [R, `vello_hybrid/src/scene.rs`, `vello_common/src/clip.rs`], so nothing panics and
the next frame starts clean.

**Test that would see it.** A shaped image, then a fill elsewhere on the surface; one pixel of the
fill has the fill's colour.

### T3. A `drop_image` that frees nothing

**Wrong code that passes** [I]: an empty body for `VelloRenderer::drop_image`. The recorder tests
show that the engine calls it, and the GPU tests release images, but nothing looks at what
the adapter still holds. Every released image would stay for the engine's life. A unit test in the
crate can assert that `images` is empty after a release.

### T4. A Vello type in the trait

`no_vello_type_leaves_the_crate` looks for lines that begin with `pub ` and contain
`vello_common` or `vello_hybrid`. `renderer.rs` imports the types by name, so their use does not
contain either word, and the methods of a public trait do not begin with `pub`.

**Wrong code that passes** [R]: `fn texture_of(&self, id: SceneImageId) -> TextureId;` in
`pub trait Renderer`. The code as it stands has no such line.

## Found sound

- **Damage.** `bounds` is the footprint cut to the shape's reach: edges rounded outward and one
  pixel more, which covers antialiasing and the 0.1 pixel a curve may stray. `ImageItem::damage`
  adds both places. Added, moved, rewritten, removed, partly outside the surface and shaped items
  were followed through `Damage::add`, `disjoint`, the A/B blit and Vello's scissors. Damage wholly
  outside the surface becomes an empty list, which Vello turns into "draw nothing", not a full
  render [R, `clamp_region_to_target`].
- **Arithmetic.** `width * height` is computed only after both sides are at most 8192. `bounds`
  works in saturating 64-bit integers; at m = 32 and above, and at the ends of `i32`, it holds at
  the limit. In `draw_image`, `shown` lies in the footprint and in the target, so the
  subtractions are non-negative and the texel numbers at most 8192. Conversions from `f64` hold at
  `i32`'s limits.
- **Not-a-number and reversed shapes.** Each gives empty bounds or a clip of zero area, and so
  no draw; reversed rectangles and negative radii are put in order in both `reach` and the draw.
- **Texels as they are.** Vello's shader reads an external texture at `Low` with one `textureLoad`
  at the truncated coordinate; at whole pixels this is the texel's middle, with half a texel to
  spare [R, `render.wesl`]. The item's draw is marked as possibly translucent, so Vello
  never puts it in its opaque pass. Order against opaque fills is kept by depth.
- **Several images in a frame.** Vello changes the binding at each change of texture, strips
  outside the damage are dropped before the runs are counted, and bindings are made anew each
  render, so none outlives a release.
- **Order of writes and frames.** `draw` submits before it returns, so a later `write_image`
  cannot reach a frame already run, and two writes before a frame leave the last.
- **Lifetime.** Release removes the engine's entry first, so no later scene passes the check. wgpu
  keeps the texture for frames in flight. `resize` moves textures and bindings to the new
  renderer. A failed creation leaves nothing in either map; the unused number is given out next,
  which is right, as nobody received it.
- **Refusals.** Every item goes through `check` before the loop, the counters or the renderer are
  touched. Plain lets through no m above 0, no opacity but 1, no colour and no coverage image, so
  Vello's `unimplemented!` for an image's opacity cannot be reached. An empty source passes and
  draws nothing.
- **The boundary.** No public item names a Vello or wgpu type. Vello's limits (atlas of 4096, the
  panic when it is full) are avoided by textures of the crate's own.
- **Forma.** A renderer without images implements the two methods it had. What `put_image` asks
  beyond that (new texels under an old id, images that survive a resize) an adapter can do by
  keeping the copies itself, with Forma unmodified.
- **Fills.** The code for `SceneSpec` is the old code with the same tolerance, so existing goldens
  should not change [I].

## Two things to know, not faults

- **A false `opaque`.** `ImageItem::opaque` says that under a false statement "the pixels are
  the renderer's own", and Vello shows the texels blended. D-130 says a wrong statement "gives a
  defined picture on every renderer", with alpha read as 255. Read as being about Spinext's
  renderers the two agree, and design/024 promises no equal bytes across renderers. If
  D-130 was meant for this crate too, Vello's adapter does not do it. For Josh.
- **An id used in another engine.** Ids start at 0 in each engine, so an id from one names another
  picture in a second, and passes its check. Nothing can go out of bounds, as the second
  engine's own size is used. The doc says an id is for its engine's scenes.

While this was read, `draw_image` held `(x - x)` for `(x - item.origin.0)` for some minutes. It
looked like a trial of the tests and is not in `0d87b8a`. The tests would catch it: every source
rectangle becomes empty and nothing is drawn.
