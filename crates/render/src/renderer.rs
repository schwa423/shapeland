// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The narrow renderer seam and its vello_hybrid implementation.
//!
//! The trait is consume-hints only (design/002, "Decision: seam, not mode"):
//! the caller hands the backend a damage region, and the contract is that
//! the backend *leaves the target containing the result*: pixels inside the
//! region byte-identical to a full render of the scene, pixels outside
//! untouched. v1 makes no promise this trait is final; it exists to keep
//! Vello types from leaking, not to be the forever abstraction.

use std::collections::HashMap;
use std::mem;

use shapeland_damage::{Damage, PixelRect};
use vello_common::TextureId;
use vello_common::color::AlphaColor;
use vello_common::geometry::RectU16;
use vello_common::kurbo::{Affine, Circle, Rect, Shape as KurboShape};
use vello_common::peniko::ImageQuality;

use crate::gpu::Gpu;
use crate::scene::{Color, Scene, SceneItem, Shape};
use crate::scene_image::{ImageDesc, ImageError, ImageItem, ImageKind, ImageSupport, SceneImageId};

/// Everything a backend needs to draw one frame into one target. Opaque
/// outside this crate: constructed by the engine, never by callers.
pub struct RenderTarget<'a> {
    pub(crate) gpu: &'a Gpu,
    pub(crate) encoder: &'a mut wgpu::CommandEncoder,
    pub(crate) view: &'a wgpu::TextureView,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

/// The renderer seam. Implementations translate [`Scene`] into their own
/// scene representation and draw `damage`'s region into the target.
///
/// The image methods have defaults, so a renderer without images implements
/// only [`render`](Self::render) and [`resize`](Self::resize). One with
/// images says how much of them it can do; it is never given an item, or an
/// image, beyond that word.
pub trait Renderer {
    /// Draws `scene`'s damaged region into `target`, leaving the target
    /// containing the result. `damage` may extend beyond the target; the
    /// implementation clamps. Never called with empty damage. The scene has
    /// passed [`Scene::check`] with this renderer's
    /// [`image_support`](Self::image_support), and its images were put.
    fn render(&mut self, scene: &Scene, target: &mut RenderTarget<'_>, damage: &Damage);

    /// Adapts to a new target size (target format never changes). Images
    /// put before are kept.
    fn resize(&mut self, gpu: &Gpu, width: u32, height: u32);

    /// What the renderer can do with an image. The answer never changes.
    fn image_support(&self) -> ImageSupport {
        ImageSupport::None
    }

    /// Takes in an image of `desc` with the texels `bytes`, tightly packed
    /// rows, or gives an image it has under `id` new texels; `desc` is then
    /// the same. Every later [`render`](Self::render) draws these texels,
    /// every earlier one the texels before them.
    ///
    /// The caller has checked `desc` against the limits and
    /// [`image_support`](Self::image_support), and the bytes' length. An
    /// image the renderer has no room for is an error, not a panic, and
    /// changes nothing.
    fn put_image(
        &mut self,
        gpu: &Gpu,
        id: SceneImageId,
        desc: ImageDesc,
        bytes: &[u8],
    ) -> Result<(), ImageError> {
        let _ = (gpu, id, bytes);
        Err(ImageError::Unsupported {
            kind: desc.kind,
            support: self.image_support(),
        })
    }

    /// Lets go of an image it was given with
    /// [`put_image`](Self::put_image). No later scene names it; frames
    /// already rendered keep their pixels.
    fn drop_image(&mut self, gpu: &Gpu, id: SceneImageId) {
        let _ = (gpu, id);
    }
}

/// The vendored vello_hybrid backend (upstream PR #1737 stack; design/002).
///
/// Each image is a texture of its own, which Vello samples as an external
/// texture, and not a part of Vello's image atlas. The atlas holds no side
/// above 4096 and 8 pages in all, its public upload panics when it is full,
/// it cannot rewrite an image in place, and it ends with the renderer that
/// [`resize`](Renderer::resize) replaces.
pub(crate) struct VelloRenderer {
    renderer: vello_hybrid::Renderer,
    resources: vello_hybrid::Resources,
    scene: vello_hybrid::Scene,
    /// The images' textures, to write to.
    images: HashMap<SceneImageId, wgpu::Texture>,
    /// The same textures as Vello finds them, by [`texture_id`].
    bindings: vello_hybrid::TextureBindings,
    format: wgpu::TextureFormat,
    /// Reused disjoint-rect scratch, converted from the damage each frame.
    rects: Vec<RectU16>,
}

impl VelloRenderer {
    pub(crate) fn new(gpu: &Gpu, format: wgpu::TextureFormat, width: u32, height: u32) -> Self {
        assert!(
            width <= u16::MAX.into() && height <= u16::MAX.into(),
            "vello_hybrid targets are u16-sized"
        );
        let (renderer, resources) = vello_hybrid::Renderer::new(
            &gpu.device,
            &vello_hybrid::RenderTargetConfig {
                format,
                width,
                height,
            },
        );
        Self {
            renderer,
            resources,
            scene: vello_hybrid::Scene::new(width as u16, height as u16),
            images: HashMap::new(),
            bindings: vello_hybrid::TextureBindings::new(),
            format,
            rects: Vec::new(),
        }
    }

    /// Replays `spec` into the retained vello scene. Whole-scene, every
    /// frame: cross-frame reuse of the strip representation is the known
    /// residual cost (design/002, "Rendering only the damage").
    fn build_scene(&mut self, scene: &Scene) {
        self.scene.reset();
        for item in &scene.items {
            let item = match item {
                SceneItem::Fill(item) => item,
                SceneItem::Image(item) => {
                    self.draw_image(item);
                    continue;
                }
            };
            self.scene.set_paint(to_vello_color(item.color));
            match item.shape {
                Shape::Rect { x0, y0, x1, y1 } => {
                    self.scene.fill_rect(&Rect::new(x0, y0, x1, y1));
                }
                Shape::Circle { cx, cy, radius } => {
                    self.scene
                        .fill_path(&Circle::new((cx, cy), radius).to_path(curve_tolerance(radius)));
                }
            }
        }
    }

    /// Adds a plain image item, cut to the target and to what it may change:
    /// the rest of the source rectangle never reaches Vello, whose
    /// coordinates are narrower than an item's.
    ///
    /// The item's `opaque` goes unused: Vello blends every external texture,
    /// so a true statement changes nothing and a false one shows the texels
    /// as they are.
    fn draw_image(&mut self, item: &ImageItem) {
        let target = PixelRect::new(0, 0, self.scene.width().into(), self.scene.height().into());
        let shown = item.bounds().clamped_to(target);
        if shown.is_empty() {
            return;
        }
        let clipped = match item.shape {
            None => false,
            Some(Shape::Rect { x0, y0, x1, y1 }) => {
                let shown = Rect::new(
                    shown.x0.into(),
                    shown.y0.into(),
                    shown.x1.into(),
                    shown.y1.into(),
                );
                let clip = Rect::new(x0, y0, x1, y1).abs().intersect(shown);
                if clip.is_zero_area() {
                    return;
                }
                self.scene.push_clip_rect(&clip);
                true
            }
            Some(Shape::Circle { cx, cy, radius }) => {
                self.scene.push_clip_path(
                    &Circle::new((cx, cy), radius).to_path(curve_tolerance(radius)),
                );
                true
            }
        };
        // `shown` lies in the footprint, one texel a pixel, so these are
        // texels of the source rectangle, at most MAX_IMAGE_SIDE.
        let u = |x: i32| (item.source.u0 + (x - item.origin.0) as u32) as u16;
        let v = |y: i32| (item.source.v0 + (y - item.origin.1) as u32) as u16;
        let texels = vello_hybrid::SampleRect {
            source_region: RectU16::new(u(shown.x0), v(shown.y0), u(shown.x1), v(shown.y1)),
            transform: Affine::translate((f64::from(shown.x0), f64::from(shown.y0))),
        };
        // Low is the nearest texel: at whole pixels, the texel itself.
        self.scene
            .draw_texture_rects(texture_id(item.image), ImageQuality::Low, [texels]);
        if clipped {
            self.scene.pop_clip_path();
        }
    }
}

/// How far the curves handed to Vello for a circle may stray from it, in
/// pixels: a tenth, or more for a huge circle. The number of curves grows
/// with the ratio of the radius to this, which 2^24 bounds; Vello's `f32`
/// coordinates place a circle that large no better.
pub(crate) fn curve_tolerance(radius: f64) -> f64 {
    (radius.abs() / f64::from(1 << 24)).max(0.1)
}

/// The name Vello knows an image's texture by.
fn texture_id(id: SceneImageId) -> TextureId {
    TextureId(id.0)
}

/// Runs `work`, or gives `None` if the GPU's memory did not suffice for it.
/// Unasked, wgpu panics then.
fn within_memory<T>(gpu: &Gpu, work: impl FnOnce() -> T) -> Option<T> {
    let scope = gpu.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let done = work();
    match pollster::block_on(scope.pop()) {
        None => Some(done),
        Some(_) => None,
    }
}

/// The most bytes that may wait for a submit, unless a write alone is large.
const MAX_WAITING: u64 = 4 << 20;

/// Gives an image's texture all its texels, or `None` without the memory.
///
/// A frame submits what was written before it. With no frame, or none that
/// changes a pixel, the bytes would wait without end, so they are submitted
/// here once [`MAX_WAITING`] or four writes of this size would be passed.
/// A frame that writes less than that gets no submit but its own.
fn write_image(gpu: &Gpu, texture: &wgpu::Texture, bytes: &[u8]) -> Option<()> {
    within_memory(gpu, || {
        let size = bytes.len() as u64;
        if gpu.unsubmitted_bytes() + size > MAX_WAITING.max(4 * size) {
            gpu.submit([]);
        }
        gpu.write_texels(texture, bytes);
    })
}

fn to_vello_color(c: Color) -> AlphaColor<vello_common::color::Srgb> {
    AlphaColor::new([c.r, c.g, c.b, c.a])
}

impl Renderer for VelloRenderer {
    fn render(&mut self, scene: &Scene, target: &mut RenderTarget<'_>, damage: &Damage) {
        self.build_scene(scene);
        let background = to_vello_color(scene.background);
        let render_size = vello_hybrid::RenderSize {
            width: target.width,
            height: target.height,
        };
        let bounds = PixelRect::new(0, 0, target.width as i32, target.height as i32);

        // The background is not in the vello scene; it is the clear color.
        // Full frames clear the viewport; partial frames clear exactly the
        // damage rects, and the region confines drawing to the same rects.
        let (clear, region) = if damage.is_full() {
            (
                vello_hybrid::ClearSettings::Viewport { color: background },
                vello_hybrid::RenderRegion::Full,
            )
        } else {
            self.rects.clear();
            for r in damage.disjoint(bounds).iter() {
                self.rects.push(RectU16::new(
                    r.x0 as u16,
                    r.y0 as u16,
                    r.x1 as u16,
                    r.y1 as u16,
                ));
            }
            (
                vello_hybrid::ClearSettings::Rects {
                    color: background,
                    rects: &self.rects,
                },
                vello_hybrid::RenderRegion::Rects(&self.rects),
            )
        };

        self.renderer
            .render(
                &self.scene,
                &mut self.resources,
                &target.gpu.device,
                &target.gpu.queue,
                target.encoder,
                &render_size,
                target.view,
                &self.bindings,
                clear,
                region,
            )
            .expect("vello_hybrid render failed");
    }

    fn resize(&mut self, gpu: &Gpu, width: u32, height: u32) {
        // The images are the device's, not the old renderer's: they stay.
        *self = Self {
            images: mem::take(&mut self.images),
            bindings: mem::take(&mut self.bindings),
            ..Self::new(gpu, self.format, width, height)
        };
    }

    /// Plain: Vello has no opacity for an image (design/024, section 8).
    fn image_support(&self) -> ImageSupport {
        ImageSupport::Plain
    }

    fn put_image(
        &mut self,
        gpu: &Gpu,
        id: SceneImageId,
        desc: ImageDesc,
        bytes: &[u8],
    ) -> Result<(), ImageError> {
        debug_assert_eq!(desc.kind, ImageKind::Color, "beyond a plain renderer");
        let ImageDesc { width, height, .. } = desc;
        let no_room = ImageError::Size { width, height };
        if let Some(texture) = self.images.get(&id) {
            return write_image(gpu, texture, bytes).ok_or(no_room);
        }

        if width.max(height) > gpu.device.limits().max_texture_dimension_2d {
            return Err(no_room);
        }
        let texture = within_memory(gpu, || {
            gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("shapeland scene image"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                // As the frame images' formats: encoded bytes, no conversion.
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        })
        .ok_or(no_room)?;
        write_image(gpu, &texture, bytes).ok_or(no_room)?;
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.bindings.insert(texture_id(id), view);
        self.images.insert(id, texture);
        Ok(())
    }

    fn drop_image(&mut self, _: &Gpu, id: SceneImageId) {
        // wgpu frees the texture once no submitted frame needs it.
        self.bindings.remove(texture_id(id));
        self.images.remove(&id);
    }
}
