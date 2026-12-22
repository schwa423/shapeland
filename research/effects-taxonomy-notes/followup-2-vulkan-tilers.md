# Notes: follow-up 2, Vulkan on mobile tile-based GPUs

Gatherer area: Assignment 2 of `gap-pass.md`: costs on Vulkan tilers (2a),
Skia's Graphite and Ganesh Vulkan backends on them (2b), presenting damage on
Android Vulkan (2c). Read 2026-12-22. Nothing was built or run.

**Three kinds of statement are kept apart.** Section 1 is measured numbers.
Section 2 is vendor guidance, with no number unless the vendor states one.
Sections 3 and 4 are read from source code and say nothing about time.

**How each source was read:**

- `SKIA` (152a825) and `FLUTTER` (31362466): raw. In section 3,
  `G/` = `SKIA/src/gpu/graphite`, `N/` = `SKIA/src/gpu/ganesh`.
- `[17Q2]`: AOSP `frameworks/base/libs/hwui`, branch `android17-qpr2-release`,
  raw file pages on android.googlesource.com. `CR/` = `chromium/src`, main,
  raw file pages on chromium.googlesource.com, 2026-12-22 (moving branch).
- [raw]: page source. [pdf]: text extracted from the slides, some slides also
  viewed. [sum]: read only through a summarizing fetch, so details may be lost.
- "(inference)" and "(memory)" as in the charter.

## 1. Measured numbers

**No source gives the cost in milliseconds of one saveLayer, blur or backdrop
pass on a phone under Skia, HWUI, RenderEngine or Impeller on Vulkan.** What
exists is mostly bandwidth, mostly on Mali, and mostly from games or samples.

### 1a. An extra pass, and load and store

| Device, API, date | What was compared | Result | Measured by; source |
|---|---|---|---|
| Mali-G71, Vulkan sample, 2220x1080 at about 60 fps, driver not given, undated | Colour LOAD against CLEAR, one pass | External reads 1533.9 against 933.7 MiB/s: about 600 MiB/s for one needless full-screen load. Predicted 575 for uncompressed RGBA8; less with framebuffer compression | Vulkan-Samples (Arm-written); [S1] [raw], device from its screenshot |
| same | Depth STORE against DONT_CARE | External writes 986.3 against 431.5 MiB/s | same |
| same | A `vkCmdClear*` command against load-op CLEAR | About 6 M more fragment cycles a second | same |
| Device not named, 2220x1080, 61.7 fps, compression off, blog 2019-10-15 | LOAD | 645 MB/s measured, 591 calculated | Arm; [A1] [sum] |
| Mali-G76 (Galaxy S10), undated | Deferred shading: one pass with two subpasses that the driver merges, against two passes | Reads 389.0 against 949.4 MiB/s; writes 127.4 against 641.1 MiB/s; tiles 262k against 615k a second; fragment jobs 57 against 99 a second | Vulkan-Samples; [S2] [raw], figures from screenshots |
| Galaxy S7 (Exynos), 2017-05-25 | Several game scenes: subpasses against separate passes with multiple targets | Baseline scene: about 30% more fps, 80% less bandwidth. Two others: about 18% and 12% fps, about 50-60% and 50% bandwidth; the last also 25% less GPU energy | Arm; [K1] [pdf] |
| **Device not named on the slide**, 2023-02, clocks locked to a sustainable level | One pass split in two (store, then load) against a subpass | 41 against 49 fps; 872 against 725 mA; GPU load 96.4 against 93.2% | Samsung (R. Potter); [SS1] [pdf], slide viewed |
| Adreno in a Meta Quest headset; which one is not named; undated | Profile of one 1216x1344 surface, 2x MSAA, 28 bins, 10.62 ms in all | Load colour 0.71 ms, load depth 0.83, store colour 1.53, store depth 0.87, binning 0.31, render 2.93, preemption 2.96. Loads and stores were about 3.9 ms together, more than the rendering | Meta; [M1] [sum] |
| Mali-G57 MP2 ("$99 phone"), 60 fps, 2024 | Per-pass times in a game | All bloom passes (start at quarter resolution, down and up a mip chain) **1.2 ms**; bilateral blur 1.1; depth downsample 0.2; post 1.1; upscale and UI 2.0; lighting 4.5 | HypeHype, SIGGRAPH 2024, p. 12; [H1] [pdf] |

The last two are the nearest thing found to a cost for a blur chain. Neither is
a UI renderer. The Quest row is an example profile in documentation, not a
controlled comparison. The Samsung row is the only paired test of a split
pass that gives absolute frame rates, and at 49 to 41 fps it is about 4 ms a frame (computed here), for
an unnamed device and workload: it does not transfer to a UI layer.

### 1b. MSAA

| Device, date | What was compared | Result | Source |
|---|---|---|---|
| Mali-G76, 2168x1080 at 60, undated | 4x MSAA resolved in the pass, against none | About 3% more bandwidth | [S3] [raw] |
| same | 4x resolved by a separate `vkCmdResolveImage`, against in-pass | About 5 GB/s more, put at about 500 mW, 20% of a 2.5 W budget (power is derived at 100 mW per GB/s, not measured) | [S3] |
| same, depth also stored | | 6.3 GB/s more (+302%), about 630 mW | [S3] |
| ARM GPUs, unnamed, undated | Ganesh with discardable (memoryless) MSAA against without | "around 50%-60%" average gain; on Adreno, mostly regressions | code comment, `SKIA/src/gpu/ganesh/vk/GrVkCaps.cpp:394-406` |

### 1c. Reading the destination

**No comparison of input attachment, rasterization-order access, local read and
copy was found on any device.** The only number is weak: in a pull request to a
game port, one person reports 0.68 ms a frame lost on a Mali-G925 MC12 (Find X8,
driver v1.r49p1, Android 17, opened 2026-11-21) when rasterization-order access
was set on all pipelines, because about 1,100 draws lost Forward Pixel Kill.
The same post reports 1.76 ms saved (8.35 to 6.59) by a tighter G-buffer, and
about 16 pass breaks a frame removed without a time for that alone.
Self-reported, method partly unstated ([P1] [sum]).

### 1d. Pipelines, barriers and layouts

| Device | Result | Source |
|---|---|---|
| Mali-G76 | Recreating the sample's two pipelines: 24.4 ms with a `VkPipelineCache`, 50.4 ms without | [S4] [raw] |
| not given in the text | Fragment-to-fragment barriers instead of conservative ones: frame time down about 13% | [S5] [raw] |
| not given in the text | Transitions from UNDEFINED defeat transaction elimination: about 10% more write bandwidth. The layouts listed as safe leave out GENERAL | [S6] [raw] |
| Mali-G57 MP2 | Wrong barriers cost about 15% of GPU performance | [H1] [pdf] |

## 2. Vendor guidance, by topic

"Nothing stated" means not in the pages read, not that the vendor has no view.

### (i) An extra pass, load and store

| Vendor | Rule | Source |
|---|---|---|
| Arm | Keep tile memory out of DRAM; merge passes that read 1:1; draw UI in the same pass as the 3D scene. No cost per pass stated | 2025-02, [A2] [pdf] |
| Arm | Merged subpasses save bandwidth but not always time, and can be slower per clock. Texture sampling has twice the rate of tile reads from Mali-G77. Merging can switch off empty-tile and transaction elimination | 2025-11-06, [A3] [sum] |
| Qualcomm | Store as little from GMEM as possible; CLEAR or DONT_CARE on load. Merging subpasses can gain "over 10% frametime", in binning mode only. The driver picks binned or direct mode per pass; with few draws direct is likely, so a small blur pass may never be tiled (last clause: inference) | undated, [Q1] [sum] |
| Imagination | As few passes as possible; the driver merges subpasses into on-chip storage. Never preserve contents unless needed. No number | undated, [I1], [I4] [sum] |
| Samsung | DONT_CARE is fastest and LOAD slowest. CLEAR is cheap on tilers but dearer on Xclipse, which is an immediate-mode GPU: **not every Android Vulkan GPU is a tiler** | 2023-02, [SS1] [pdf] |
| Samsung | A read outside the current pixel needs a separate pass; align the render area to the granularity | undated, [SS2] [sum] |
| Android | Beginning and ending a pass is expensive on most mobile GPUs. No number | undated, [G1] [raw] |

### (ii) MSAA and transient attachments

| Vendor | Rule | Source |
|---|---|---|
| Arm | Never store multisampled data; resolve in the pass | [A2] |
| Qualcomm | 2x is "likely nearly free"; allocate the attachment lazily | [Q1] |
| Imagination | Lazily allocated, resolved on chip (2x in the example). Older drivers ignore the transient flag | [I1], [I2] |
| Samsung | In-pass resolve far better than `vkCmdResolveImage` | [SS2] |
| Meta (Adreno) | A resolve in an intermediate subpass breaks the merge. Subpass reads of 2x are free on Adreno 540 and 650, of 4x not | [M1] |

### (iii) Reading the destination

| Vendor | Rule | Source |
|---|---|---|
| Arm | Older Mali GPUs order these reads by default: a self-dependency must be declared, a barrier is not needed. Rasterization-order access from driver r36p0 (r40p0 for the EXT name), `shader_tile_image` r44p1, local read r49p1. Cost of any of them: nothing stated | 2024-01-30, 2025-11-06, [A4], [A3] [sum] |
| Arm | On Mali-G925 the hidden-surface prepass ends at the first draw that reads the framebuffer in the shader: put such draws last | [A2] |
| Qualcomm | **Framebuffer fetch turns off LRZ writes** (early depth rejection) until the next clear. For subpass merging, the read must be declared as an input-attachment read | [Q1] |
| Qualcomm | `VK_QCOM_tile_memory_heap` keeps an image in GMEM across passes, and it can be sampled. Heap of 8 to 14 MB; Snapdragon 8 Elite Gen 5; up to 10% power claimed. It bears on layers and blurs because sampling is not limited to the same pixel (inference). `VK_QCOM_image_processing` has weighted and box filters up to 64x64 | 2026-02, [Q2] [pdf] |
| Imagination | Same pixel only, through an input attachment. No number | [I1], [I4] |
| Khronos | Recommends `VK_KHR_dynamic_rendering_local_read` for new code. No number | [K2] [raw] |

### (iv) Pipelines

| Vendor | Rule | Source |
|---|---|---|
| Qualcomm | Create at start-up; the 2026 talk advises a pipeline cache | [Q1], [Q2] |
| Imagination | Create at start-up, use a cache; warm-up frames are unnecessary | [I3] |
| Arm, Samsung | Nothing stated in the pages read, beyond the Arm-written sample in 1d | |
| Android | In 2026-02 the 2021, 2022 and 2025 profiles covered 96.05, 86.61 and 81.5% of active Vulkan devices. Most devices get no driver updates, so workarounds stay needed | [G2] [pdf] |

## 3. Skia on Vulkan for tilers (from the code)

### 3a. The two backends

Rows follow `impeller-design.md` §1b.

| | Graphite Vulkan | Ganesh Vulkan |
|---|---|---|
| Offscreen MSAA | Only for passes that need it, 4x by default (`SKIA/include/gpu/graphite/ContextOptions.h:61`). Off if the client asks for 1 sample, avoids depth, or the device is listed (`G/Caps.h:173-176`) | 4x internal by default (`SKIA/include/gpu/ganesh/GrContextOptions.h:194`). Opt-in on Imagination, because of lockups (`GrContextOptions.h:319`; `N/vk/GrVkCaps.cpp:561-571`) |
| How MSAA is resolved | In the pass. With `VK_EXT_multisampled_render_to_single_sampled` where supported (off on Qualcomm drivers before 512.822), else a discarded multisampled attachment plus a resolve attachment (`G/RenderPassDesc.cpp:71-94`; `G/vk/VulkanCaps.cpp:786-791`) | In the pass where discardable MSAA is preferred: ARM, and Imagination by opt-in. No use of the extension (`N/vk/GrVkCaps.cpp:394-427`; grep) |
| Transient MSAA and depth | On any device with lazily allocated memory, no vendor excluded (`G/vk/VulkanCaps.cpp:196-210, 1109-1110`). Shared between passes (`G/task/RenderPassTask.cpp:201-226`) | Memoryless only on ARM, and Imagination by opt-in (`N/vk/GrVkCaps.cpp:407-427`) |
| Continuing an MSAA pass after a break | An extra first subpass draws the resolved image back into the samples (`G/vk/VulkanCommandBuffer.cpp:880-925`). On Qualcomm and Imagination the render area is then the whole target (`G/vk/VulkanCaps.cpp:726-739`; `VulkanCommandBuffer.cpp:1168-1173`) | Same method; whole target on Qualcomm, ARM and Imagination (`N/vk/GrVkOpsRenderPass.cpp:210-217, 323-336`; `N/vk/GrVkCaps.cpp:589-601`) |
| Load and store | Colour: load, clear or discard; always stored. Depth and stencil: always cleared, never stored (`G/RenderPassDesc.cpp:50, 101-120`) | Clears preferred to loads, full-target clears preferred, stencil discarded, on ARM, Qualcomm and Imagination (`N/vk/GrVkCaps.cpp:305-310, 431-437`) |
| Render area | Limited to the draws' bounds, rounded to the granularity (`G/vk/VulkanCommandBuffer.cpp:1028, 1172-1183`) | Same (`N/vk/GrVkOpsRenderPass.cpp:156-232`) |
| Destination read | Always an input attachment; no framebuffer fetch (`G/vk/VulkanCaps.cpp:1439-1446`). ARM, Imagination, or devices with rasterization-order access: no barrier. Others, so Adreno without that extension: a by-region barrier before the draws that read (`VulkanCaps.cpp:290-301`; `VulkanCommandBuffer.cpp:1363-1395`; `G/draw/DrawContext.cpp:184-188`) | Input attachment with a barrier, for single-sampled draws. **Not on Adreno**, where the code says it fails: texture barriers are off, so each read closes the pass and copies (`N/vk/GrVkCaps.cpp:638-642, 1981-1990`; `N/GrCaps.cpp:511-518`; `N/SurfaceDrawContext.cpp:2098-2126`). MSAA draws also fall outside it |
| Does a destination read end the pass? | No. It can force draws apart into ordered layers (`G/draw/DrawListLayer.cpp:212`), so it costs batching | No on ARM; yes on Adreno |
| Subpasses | One draw pass per render pass, so 1:1 passes are never merged (`G/task/RenderPassTask.cpp:74, 156`; TODO at `G/draw/DrawContext.cpp:304-306`) | Only the MSAA reload subpass was found |
| Dynamic rendering local read | Not used by either. The shared feature list knows the name (`SKIA/src/gpu/vk/VulkanPreferredFeatures.cpp:135, 204`) | |
| Compute | **Off on Vulkan** (`G/vk/VulkanCaps.cpp:191-192`). Storage buffers also off, for performance regressions (`:157`, b/353983969) | none |
| Path strategy | Default: tessellation with MSAA, with or without a small atlas. **At sample count 1: `kRasterAtlas`**, paths rasterized on the CPU and uploaded. The Vello strategies need compute, so cannot run (`G/RendererProvider.cpp:63-72, 101-111`) | A chain of renderers. With 1 sample its GPU atlas drops out (`N/ops/AtlasPathRenderer.cpp`, `IsSupported`) |
| Pipelines | `VK_EXT_graphics_pipeline_library` used with fast linking, and on ARM regardless (`G/vk/VulkanCaps.cpp:318-323`). Several dynamic states off on older ARM and Qualcomm drivers (`:750-784`). Cache saved through the client's storage (`G/vk/VulkanSharedContext.cpp:113-239`) | One `VkPipelineCache`, seeded from the client's persistent cache (`N/vk/GrVkResourceProvider.cpp:52-64`) |

- RenderEngine sets sample count 1 (AN:473-478), so it is in the
  `kRasterAtlas` column: **a general path there is CPU work**. Rects, rounded
  rects, text and analytic blurs do not go through that atlas
  (`G/RendererProvider.h:41-73`).
- Any Graphite pass with draws has a depth attachment unless the client avoids
  depth (`G/draw/DrawContext.cpp:283-290`). It is transient where possible.
- The colour attachment is in the GENERAL layout inside every Graphite pass.
  A comment says this is efficient because the first and last layouts are
  COLOR_ATTACHMENT_OPTIMAL (`G/vk/VulkanRenderPass.cpp:222-230`). This bears
  on the open question in `impeller-design.md` ("Destination reads on Vulkan").
  Whether Impeller's initial and final layouts match was not checked.

### 3b. Passes for one layer and one blur (counted from code, not observed)

Both backends use one blur path, since Ganesh's filter backend also runs
`SkShaderBlurAlgorithm` (`N/image/GrImageUtils.cpp:742-829`;
`SKIA/src/core/SkImageFilterTypes.cpp:2613-2740`).
Let N be the downscale passes, B the kernel passes.

- **N** depends on sigma in layer pixels. The kernel is capped at sigma 4
  (`SkBlurEngine.h:194`) and the source is halved until it fits
  (`SkImageFilterTypes.cpp:1948-1971, 2267-2368`). X and Y shrink in the same
  passes. Worked out here from that code:

| Sigma | up to 4 | to about 8.9 | to about 17.8 | to about 35.6 | to about 71 |
|---|---|---|---|---|---|
| N | 0 | 1 | 2 | 3 | 4 |

- **B** is 2 (X, then Y). It is 1 for a tiny blur whose 2D kernel has at most 28
  taps (sigma up to about 0.67 on both axes) or if one axis is unblurred
  (`SkBlurEngine.cpp:1688-1762`).
- The upscale is not a pass. It is part of the final textured draw.
- Not counted: an extra resolve pass for some transforms
  (`SkImageFilterTypes.cpp:2206-2225`), a pass at N = 0 where a colour filter or
  crop must be baked in (`:2143-2162`), atlas uploads.

| Case | Passes beyond the parent's own | At sigma 10 | At sigma 30 |
|---|---|---|---|
| `saveLayer` with a blur | layer 1 + N + B; the result is drawn inside the parent's pass | 5 | 6 |
| Backdrop blur (`saveLayer` with `fBackdrop`) | N + B + layer 1 + parent restarted 1 | 6 | 7 |

- **The difference is the parent.** For an ordinary layer the parent's draws
  are still pending, so Graphite runs the layer first and the parent stays one
  pass (inference from `G/Device.cpp:2443-2481`). Ganesh reorders to the same
  end by default (`GrContextOptions.h:156-162`).
- For a backdrop, `snapSpecial` flushes the parent and wraps its texture
  without a copy (`G/Device.cpp:2601-2629`). The parent stores, and later
  resumes with a load; with MSAA it also redraws the resolve into the samples.
  A target that cannot be sampled is copied instead.
- Several backdrop blurs in sequence split the parent once each (inference). That is
  the case for sharing one backdrop among them.
- Every pass above stores its result, and all but the layer sample the previous
  one at neighbouring pixels. None can become a subpass or an input-attachment
  read under core Vulkan (inference).
- Impeller, for comparison: three blur passes and a restarted parent
  (`impeller-design.md` §1b).

## 4. Presenting damage on Android Vulkan

| Renderer | Answer | Mechanism | Source |
|---|---|---|---|
| **HWUI** | **Yes**, on by default, same policy as on GL | Its own buffer age from its own present counter; joins the damage of the missed frames; clips the canvas to it; passes surface damage to the window. Does not use `VkSwapchainKHR` or `VK_KHR_incremental_present` | [17Q2] `Properties.cpp:43-44`; `renderthread/VulkanManager.cpp:544-546, 752-753`; `renderthread/VulkanSurface.cpp:496-520, 539-543`; `renderthread/CanvasContext.cpp:1291-1339`; `pipeline/skia/SkiaPipeline.cpp:377-384` |
| **Chrome, SurfaceControl** | **Yes** | Chrome allocates the buffers and tracks damage per buffer. The presenter reports partial swap, and the root overlay's damage goes to the compositor with the transaction (feature on by default) | `CR/components/viz/service/display_embedder/output_presenter_gl.cc:42`; `buffer_queue.cc:50-70` (same directory); `CR/ui/gl/gl_surface_egl_surface_control.cc:187-209`; `CR/ui/gl/gl_features.cc:373` |
| **Chrome, Vulkan swapchain** | **Yes** | Damage kept per swapchain image; `VK_KHR_incremental_present` if the device has it | `CR/.../skia_output_device_vulkan.cc:310, 393-409`; `CR/gpu/vulkan/vulkan_swap_chain.cc:68-70, 376-389` |
| **WebView, Vulkan** | **No** | It records into the app's secondary command buffer; the capability is set false. HWUI's own damage still applies around it (inference) | `CR/.../skia_output_device_vulkan_secondary_cb.cc:35` |
| **Impeller, Vulkan** | **No** | The frame reports no partial-repaint support, so the rasterizer computes no damage. Neither swapchain passes damage on: no present regions on the KHR one, no damage region in the SurfaceControl one | `FLUTTER/engine/src/flutter/shell/gpu/gpu_surface_vulkan_impeller.cc:130-140, 254`; `shell/common/rasterizer.cc:814`; `impeller/renderer/backend/vulkan/swapchain/khr/khr_swapchain_impl_vk.cc:512-517`; `impeller/toolkit/android/surface_transaction.cc:75-89` |

Chrome picks in this order: secondary command buffer, SurfaceControl, swapchain
(`CR/.../skia_output_surface_impl_on_gpu.cc:2151-2189`).

**When HWUI falls back to a full redraw:** the window changed size, the surface
is new, the buffer has no valid contents (age 0), or it is older than the damage
history (`CanvasContext.cpp:1292-1328`). A changed pre-transform also
invalidates the buffers (`VulkanSurface.cpp:425-427`).

**Impeller's reason.** None is stated for Vulkan. The history is about GLES:
flutter/flutter#123353, opened 2023-03-23, says partial repaint failed on some
Android devices, mostly Adreno 3xx by one report. Triage removed it on
2023-04-03 for lack of testing and so of confidence. On 2023-06-05 a team member
said it would not be tried again on GLES and would be revisited with
Vulkan and Impeller
(https://github.com/flutter/flutter/issues/123353 [sum]). The checkout shows it
has not been. Newer code now depends on its absence: the deferred root surface
says it is "only sound while partial repaint is disabled"
(`FLUTTER/engine/src/flutter/shell/platform/android/surface/deferred_root_surface.h:26`).
So the obstacle was device trust, not a limit of Vulkan (inference).

**Two separate savings.** Redrawing less needs only buffer age or per-image
tracking, which the application can do itself. Telling the compositor needs
surface damage, a transaction's damage region, or `VK_KHR_incremental_present`.
Chrome's swapchain path does the first even without the extension.

## Retention

- On a tiler the retained thing is the 1x resolved image. MSAA samples, depth
  and stencil are discarded by both Skia backends, so any interruption loses
  them and must rebuild from the resolve (section 3a).
- A cached layer or blur saves all of its own passes, not just shading: at
  sigma 10, five passes become one textured draw (section 3b).
- A cached *backdrop* blur also saves the parent's split, if nothing beneath
  changed (inference).
- Damage across frames works on Vulkan where the renderer keeps per-buffer
  history: HWUI and Chrome (section 4).
- `VK_QCOM_tile_memory_heap` retains images in tile memory between passes of
  one submission, on very recent Adreno only.

## Looked for and not found

- Milliseconds for a saveLayer, blur or backdrop pass on any phone, in any of
  the four UI renderers on Vulkan. Skia and Flutter run such jobs on Pixel
  phones; no results were found published in what was read.
- Any paired measurement of the four ways to read the destination.
- The cost of an extra pass on an Adreno **phone**: only a headset profile and
  a vendor percentage.
- **Any number at all for PowerVR.**
- Arm's Mali Best Practices guide. The documentation host forbids automated
  reading and the other address returned only a title. Its rules are taken here
  from Arm's talks and blogs instead. A person should read it (document 101897).
  **Since read (2026-12-22): see the last section of this file.**
- Qualcomm's older page on tiling: redirects to a landing page.
- A device or date for Ganesh's 50-60%.
- A stated reason, specific to Vulkan, for Impeller's lack of partial repaint.
- Whether Skia's teams measured Graphite's barrier per destination read on Adreno.

## Contradictions between sources

- **Correction to `android.md:488`** ("Ganesh uses an input attachment with a
  barrier"): true on ARM, false on Adreno, where it copies.
- **Graphite and Ganesh disagree about Adreno.** Ganesh says input-attachment
  reads with barriers fail there. Graphite uses exactly that, with no Adreno
  exception found. Neither explains the other.
- **Graphite disagrees with itself about ARM.** The capability comment says not
  to add a self-dependency on ARM because it costs performance
  (`G/vk/VulkanCaps.cpp:290-291`). The render-pass code adds one to every pass
  without rasterization-order access, ARM included, calling it "basically free"
  (`G/vk/VulkanRenderPass.cpp:283-298`). What ARM really skips is the per-draw
  barrier. Arm's own advice is to declare the self-dependency.
- **Discardable MSAA on Adreno:** Ganesh leaves it off after regressions;
  Graphite applies it everywhere; Qualcomm recommends it.
- **Subpasses:** Arm's 2017 talk and its sample show large gains; Arm in
  2025-11 says they may gain no time and can lose some. The old numbers are
  mostly bandwidth and come from older GPUs.
- **CLEAR:** as cheap as DONT_CARE on tilers, not on Samsung's Xclipse.
- **GENERAL layout:** Skia's comment calls it efficient within a pass; the
  Vulkan sample leaves it off its list of layouts safe for transaction
  elimination. Both may hold, as the sample is about transitions.

## Leads for other areas

- **The missing numbers must be measured.** A useful minimum on one Mali, one
  Adreno and one PowerVR phone: an added full-screen pass with load and store;
  the same limited to a small render area; one blur at sigma 10; one
  destination read by each method; one split of the parent. Clocks locked.
- Vello and other compute designs: both Skia backends run without compute on
  Vulkan today, so Skia gives no evidence for compute on Android.
- `VK_QCOM_tile_memory_heap` and `VK_QCOM_image_processing` for blurs.
- How RenderEngine's own blur counts passes: it does not go through
  `saveLayer`, so section 3b does not describe it (AN covers it).

## Web sources

- [S1] https://github.com/KhronosGroup/Vulkan-Samples/tree/main/samples/performance/render_passes ;
  [S2] `.../subpasses`; [S3] `.../msaa`; [S4] `.../pipeline_cache`;
  [S5] `.../pipeline_barriers`; [S6] `.../layout_transitions`
- [K1] https://www.khronos.org/assets/uploads/developers/library/2017-khronos-uk-vulkanised/003-Vulkan-Multipass_May17.pdf
- [K2] KhronosGroup/Vulkan-Guide, `tile_based_rendering_best_practices.adoc`
- Arm blog base: https://developer.arm.com/community/arm-community-blogs/b/mobile-graphics-and-gaming-blog/posts/ :
  [A1] `picking-the-most-efficient-load-store-operations`;
  [A3] `vulkan-subpasses-the-good-the-bad-and-the-ugly`;
  [A4] `framebuffer-fetch-in-vulkan`
- [A2] https://www.vulkan.org/user/pages/09.events/vulkanised-2025/T18-Pete-Harris-Arm-MobileBestPractices.pdf
- [Q1] https://docs.qualcomm.com/doc/80-78185-2/topic/mobile_best_practices.html
- [Q2] https://vulkan.org/user/pages/09.events/vulkanised-2026/1645-Srihari-Alla-Qualcomm.pptx.pdf
- Imagination base: https://docs.imgtec.com/performance-guides/graphics-recommendations/html/topics/ :
  [I1] `using-render-passes-and-sub-passes.html`;
  [I2] `performing-msaa-on-powervr-using-vulkan.html`;
  [I3] `optimising-pipelines.html`.
  [I4] https://docs.imgtec.com/sdk-documentation/html/framework/renderpass-pls-strategies.html
- [SS1] https://vulkan.org/user/pages/09.events/vulkanised-2023/vulkanised_2023_battle_tested_optimisations_for_mobile_v2.pdf
- [SS2] https://developer.samsung.com/galaxy-gamedev/resources/articles/renderpasses.html
- [G1] https://developer.android.com/ndk/guides/graphics/design-notes
- [G2] https://vulkan.org/user/pages/09.events/vulkanised-2026/1200-Ian-Elliot-Vulkan%20on%20Android.pptx.pdf
- [M1] https://developers.meta.com/horizon/documentation/unreal/po-advanced-gpu-pipelines/
- [H1] https://community.arm.com/cfs-file/__key/communityserver-blogs-components-weblogfiles/00-00-00-20-66/siggraph_5F00_mmg_5F00_2024_5F00_HypeHype.pdf
- [P1] https://github.com/mamcjr/TOTKDroid/pull/80

## Arm GPU Best Practices guide, read on the owner's behalf (2026-12-22)

**Version.** Arm GPU Best Practices Developer Guide, document 101897, revision
4.0 (issue 0400-11), issued 2026-10-26.

**How it was read.** In the app's built-in browser, because scripts load the
text; an earlier plain page load returned only a shell. 29 page loads of at most
30, about 10 seconds apart. Non-essential cookies were rejected; no sign-in, form
or download. The landing page says use of the document requires having reviewed
and accepted Arm's terms; they were neither opened nor accepted during this
reading. No text addressed to automated readers was seen.

**Where I stopped.** After page 29, paused for a GPU timing run. Still to read, by
value: "Staging buffers", "Lossy framebuffer compression", "HDR rendering", "Buffer
types", "Buffer memory access", "Relaxed precision types", "Stencil updates",
"Variable rate shading", and the three "Swapchains" subsections (image count,
surface rotation, semaphores). One load is left of the 30.

**What kind of source this is.** Vendor guidance. **No number below is tied to a
named GPU as a measurement**: the one bandwidth pair names no device, and the rest
are limits or recommended sizes. "Not found" means not in the 29 pages. The
chapters on draw calls, vertices, primitives, geometry, ray tracing and machine
learning were not opened either.

Section titles are in quotation marks. Everything is paraphrased.

### 1. Render passes, load and store

- LOAD copies system memory into tile memory. CLEAR, DONT_CARE and NONE have no
  load cost. STORE copies out; DONT_CARE and NONE do not. NONE as a store
  operation suits an attachment the pass only reads. "Attachment load and store
  operations"
- Clear with the load operation. `vkCmdClearAttachments` behaves like a draw and
  adds shader work; clearing the image before the pass adds memory traffic. Same
  section.
- Keep related drawing in one pass and merge sequential passes where the algorithm
  allows. A split that needs the earlier contents costs a store and a reload. No
  time or bandwidth is given for it. "Render pass scope"
- Do not blit an image only to feed the next pass: draw it, scaled if need be, at
  the start of that pass. Arm's example is upscaling a 3D scene under a UI. Same
  section.
- Limit `renderArea` to what must be updated and align it to the reported
  granularity. "Render area"
- Subpasses merge only if all of these hold: at least one memory read or write is
  saved; at most 8 unique colour or input attachments; same depth and stencil
  attachment; same sample count; by-region dependencies; colour storage per
  pixel within the GPU's limit. "Multipass rendering with subpasses"
- Aim for 128 bits per pixel of colour or less, and never over 256; some older GPUs
  stop at 128. Beyond the limit tiles shrink, which can be severe. Same section.
- `VK_EXT_subpass_merge_feedback` reports whether and why subpasses merged. Same
  section.

### 2. MSAA

- **The one bandwidth figure:** 4x at 1080p and 60 fps is about 3.9 GB/s with a
  separate transfer resolve and about 0.5 GB/s resolved in the pass. No GPU or
  format is given. It looks calculated, not measured: 32-bit samples written once
  and read once give 3.98 GB/s, and one resolved write 0.50 (computed here).
  "Multisampling"
- 2x and 4x are recommended as having little overhead. Above 4x, profile, since
  tile storage and processing rise. No cost by sample count. Same section.
- Resolve in the pass (`pResolveAttachments`, or `resolveMode` with dynamic
  rendering), DONT_CARE on the samples, transient usage and lazily allocated memory.
  Same section.
- Mixed sample counts stop subpasses merging, so samples are stored and reloaded.
  Same section.
- Blending runs for every covered sample, so blended overdraw costs more under
  MSAA. "Blending"
- Multisampled render to single sampled: not found.

### 3. Reading the destination

- For the same pixel, use subpasses or framebuffer-fetch extensions, not a pass
  split or a copy. "Render pass scope". With dynamic rendering, use
  `VK_KHR_dynamic_rendering_local_read`. "Multipass rendering with subpasses".
  **No cost comparison between the methods.**
- **A shader read of the tile counts as blending for Forward Pixel Kill**, so
  such a draw cannot hide what is beneath it. Local read and rasterization-order
  access are both named. This supports the mechanism behind [P1] in section 1c,
  not its number. "Hidden surface removal"
- On Immortalis-G925, Mali-G725 and later, the fragment prepass stops in a tile at
  the first incompatible draw. Listed cases include a framebuffer read used in a
  cross-lane subgroup operation, and blended draws that also write depth or
  stencil. **This is narrower than [A2]**, which says any shader framebuffer read
  ends it. Same section.
- Before Mali-G710 there is one dependency tracker per pixel, so a fragment stalls
  at its first tile access until it is the oldest there. From G710 there are
  several, by attachment. Keep read-only and written data in separate
  attachments, and access them in a consistent order. "Attachment access and
  grouping"
- Fixed-function blending covers normalized and floating-point formats, MSAA
  included. 32-bit float attachments and logical operations use a blend shader,
  at more cost. Other blend operations may cost extra; which is not said.
  Advanced blend equations are not mentioned. "Blending"
- Split a large panel into an opaque centre, unblended, and blended edges, so the
  content behind the centre can be discarded. Same section.
- The local-read layout, UNDEFINED and, by default, GENERAL are unsafe for
  transaction elimination. Remedies: GENERAL only in the subpass that needs it,
  with safe initial and final layouts (not possible with dynamic rendering), or
  `VK_KHR_unified_image_layouts`, under which an eligible image may stay in
  GENERAL. This qualifies the "GENERAL layout" contradiction above. "Transaction
  elimination"

### 4. Blur, post-processing and downsampling

**No blur, bloom, post-processing or downsampling section was found.** What bears on it:

- Nearest and bilinear filtering run at full rate; trilinear takes two passes
  through the filter. "Texture sampling"
- Formats up to 32 bits per pixel sample at full speed from Mali-G71, up to 64
  from Mali-G620. Avoid RGBA16F by default; the 32-bit HDR formats use less
  bandwidth. Same section.
- An explicit constant level of detail is free at 0 from G71, at whole levels 0 to
  15 from G77, and at any constant from G615. This matters to mip-chain blurs
  (inference). Same section.
- Write images in render passes, not compute, to keep compression. "Lossless
  framebuffer compression"

### 5. Compute

- Where either would do, the graphics pipeline is often more efficient. Attachment
  writes usually have higher throughput than `imageStore`, which competes for the
  load/store unit, and they keep framebuffer compression and transaction
  elimination. Compute wins when its features allow a better algorithm.
  "Choosing to use compute shaders"
- **Shared memory has no dedicated hardware.** It is system memory behind the
  load/store cache, no faster than a storage buffer. Use little, prefer subgroup
  operations, never copy read-only data into it. "Shared memory"
- Start at 64 work items, in a multiple of the subgroup size, near-square for
  images, no larger than the algorithm needs. Barriers idle threads, worse with
  large groups or high register use. "Mali-G2" (as the guide names it) holds 512
  to 2048 threads a core. "Workgroup sizes"
- Atomics on one location run one invocation at a time within a subgroup, and
  cache lines migrate between cores. Reduce by subgroup first, keep per-core
  copies and sum them later (`VK_ARM_shader_core_builtins`), space cross-core
  atomics 64 bytes apart. No cost given. "Atomics"
- Compute can overlap fragment work, but not the vertex or binning queue. Work that
  makes compute or vertex wait on fragment output can leave a bubble. "Pipeline
  synchronization", "GPU workload pipelining"

### 6. Bandwidth and buffer mapping

- Lossless compression (AFBC) needs a 2D, single-sampled, optimally tiled image, at
  most 16 bits a component, **without storage or host-transfer usage** and without
  aliasing. It saves bandwidth, not memory. "Lossless framebuffer compression"
- Uncached coherent memory: for data the CPU only writes, in sequence; CPU reads
  are slow. Cached memory: for read-back, with manual flush and invalidate unless
  the device also offers it coherent. Keep often-used buffers mapped. "Mapping
  memory on the CPU"
- Lazily allocated memory only for attachments never written out; backing it later
  costs CPU time. Same section.
- Copies between device-owned images should be render passes: a transfer barrier
  can wait on unrelated work in another queue. Pipeline barriers are the cheapest
  synchronization; split events are costly. "Pipeline synchronization"

### 7. Partial updates and damage

- Nothing found on buffer age, incremental present or damage regions. The
  "Swapchains" chapter lists only image count, rotation and semaphores (its
  subsections were not opened).
- Nearest guidance: `renderArea` (heading 1) and transaction elimination, which
  skips writing unchanged **16x16-pixel** regions. Arm names static UI and 2D
  scenes as good cases. It saves the write, not the shading (inference).
- Its conditions: first colour attachment, one sample, one mip level, not
  transient, safe layouts between frames, memory not aliased. "Transaction
  elimination"

### 8. Pipelines

This fills the Arm half of the "Nothing stated" row in section 2(iv).

- Create pipelines outside the render loop, on several threads. The compiler uses
  up to 4 threads a shader stage; beyond 4 the gain falls off. "Compiling shader
  programs"
- Use a pipeline cache, save it to disk and reload it. If a smaller cache is
  requested, the entries with the most hits come first. Same section.
- Use dynamic state to cut permutations, but not for state that never changes.
  Derivative and disable-optimization flags are ignored. Same section.
- `VK_EXT_graphics_pipeline_library`: fast link first, then full link-time
  optimization in the background. **Yet Arm does not recommend it for new
  projects**, as the API is moving to shader objects, **which Arm drivers do not
  support.** Skia Graphite uses the library on ARM (section 3a). Same section.
- No compile times given.

### Pages loaded

Times are PST. The first two are approximate; the rest are the browser's own
navigation times. `B/` = https://support.arm.com/documentation/101897/0400/

1. about 09:17:10, https://developer.arm.com/documentation/101897/latest/ (redirected
   to https://support.arm.com/documentation/101897/latest/)
2. about 09:17:38, `B/Fragment-processing`
3. 09:17:56, `B/Fragment-processing/Render-passes`
4. 09:18:06, `B/Fragment-processing/Multisampling`
5. 09:18:16, `B/Fragment-processing/Multipass-rendering-with-subpasses`
6. 09:18:26, `B/Fragment-processing/Attachment-access-and-grouping`
7. 09:18:38, `B/Fragment-processing/Blending`
8. 09:18:48, `B/Fragment-processing/Transaction-elimination`
9. 09:18:58, `B/Compute-shading`
10. 09:19:20, `B/Fragment-processing/Render-passes/Attachment-load-and-store-operations`
11. 09:19:30, `B/Fragment-processing/Render-passes/Render-pass-scope`
12. 09:19:39, `B/Fragment-processing/Render-passes/Render-area`
13. 09:19:52, `B/Compute-shading/Choosing-to-use-compute-shaders`
14. 09:20:02, `B/Compute-shading/Workgroup-sizes`
15. 09:20:12, `B/Compute-shading/Shared-memory`
16. 09:20:22, `B/Buffers`
17. 09:20:31, `B/Swapchains`
18. 09:20:41, `B/CPU-overhead`
19. 09:20:51, `B/Shader-programs`
20. 09:21:08, `B/CPU-overhead/Compiling-shader-programs`
21. 09:21:19, `B/CPU-overhead/Mapping-memory-on-the-CPU`
22. 09:21:29, `B/Shader-programs/Atomics`
23. 09:21:38, `B/Textures`
24. 09:21:48, `B/Application-logic`
25. 09:22:06, `B/Textures/Texture-sampling`
26. 09:22:16, `B/Textures/Lossless-framebuffer-compression`
27. 09:22:25, `B/Application-logic/GPU-workload-pipelining`
28. 09:22:35, `B/Application-logic/Pipeline-synchronization`
29. 09:22:45, `B/Application-logic/Hidden-surface-removal`
