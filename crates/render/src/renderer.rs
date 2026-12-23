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

use shapeland_damage::{Damage, PixelRect};
use vello_common::color::AlphaColor;
use vello_common::geometry::RectU16;
use vello_common::kurbo::{Circle, Rect, Shape as KurboShape};

use crate::gpu::Gpu;
use crate::scene::{Color, Scene, SceneItem, Shape};
use crate::scene_image::{ImageDesc, ImageError, ImageSupport, SceneImageId};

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
pub(crate) struct VelloRenderer {
    renderer: vello_hybrid::Renderer,
    resources: vello_hybrid::Resources,
    scene: vello_hybrid::Scene,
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
                SceneItem::Image(_) => todo!("i6"),
            };
            self.scene.set_paint(to_vello_color(item.color));
            match item.shape {
                Shape::Rect { x0, y0, x1, y1 } => {
                    self.scene.fill_rect(&Rect::new(x0, y0, x1, y1));
                }
                Shape::Circle { cx, cy, radius } => {
                    self.scene
                        .fill_path(&Circle::new((cx, cy), radius).to_path(0.1));
                }
            }
        }
    }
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
        *self = Self::new(gpu, self.format, width, height);
    }

    fn image_support(&self) -> ImageSupport {
        todo!("i6")
    }

    fn put_image(
        &mut self,
        gpu: &Gpu,
        id: SceneImageId,
        desc: ImageDesc,
        bytes: &[u8],
    ) -> Result<(), ImageError> {
        let _ = (gpu, id, desc, bytes);
        todo!("i6")
    }

    fn drop_image(&mut self, gpu: &Gpu, id: SceneImageId) {
        let _ = (gpu, id);
        todo!("i6")
    }
}
