// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The engine: owns the GPU, the A/B images, and a renderer, and executes
//! the frameloop's pixel operations (design/002 loop steps 3-6).

use std::collections::HashMap;

use shapeland_damage::{Damage, PixelRect};
use shapeland_frameloop::{FrameLoop, FrameOps, FrameReport, ImageId};

use crate::gpu::{Gpu, PresentSurface};
use crate::images::FrameImages;
use crate::pixels::{Pixels, pixels_match, read_texture};
use crate::renderer::{RenderTarget, Renderer, VelloRenderer};
use crate::scene::{Scene, SceneSpec};
use crate::scene_image::{
    ImageDesc, ImageError, ImageSupport, MAX_IMAGE_SIDE, MAX_IMAGE_TEXELS, SceneError, SceneImageId,
};

/// Cumulative frame-work counters (skeleton for the M5 measurements; the
/// design's "pixels blitted / rendered / copied per frame").
#[derive(Clone, Copy, Debug, Default)]
pub struct Counters {
    /// Frames executed through [`Engine::run_frame`].
    pub frames: u64,
    /// Pixels blit-forwarded between the A/B images (disjoint, exact).
    pub pixels_blitted: u64,
    /// Pixels handed to the renderer as damage (disjoint view; the renderer
    /// may touch fewer after its own culling).
    pub pixels_rendered: u64,
    /// Pixels copied to the presentation surface (the macOS shim's price).
    pub pixels_copied_out: u64,
    /// Individual blit rects issued.
    pub blit_rects: u64,
    /// Individual damage rects handed to the renderer.
    pub render_rects: u64,
}

/// Owns GPU, images, and renderer; executes frames planned by [`FrameLoop`].
pub struct Engine {
    gpu: Gpu,
    images: FrameImages,
    renderer: Box<dyn Renderer>,
    /// The images the renderer has, for use in scenes.
    scene_images: HashMap<SceneImageId, ImageDesc>,
    /// The number of the next image; only ever counted up.
    next_scene_image: u64,
    counters: Counters,
    check_blits: bool,
}

impl Engine {
    /// An engine rendering `width`x`height` frames in `format`, with the
    /// vello_hybrid backend. For presentation the format must match the
    /// surface's ([`PresentSurface::format`]); headless callers pick any
    /// renderable four-byte format (tests use RGBA8).
    pub(crate) fn with_format(
        gpu: Gpu,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
    ) -> Self {
        let renderer = Box::new(VelloRenderer::new(&gpu, format, width, height));
        Self::with_renderer(gpu, renderer, format, width, height)
    }

    /// An engine as [`with_format`](Self::with_format)'s with any renderer,
    /// itself made for `format` and the size.
    pub(crate) fn with_renderer(
        gpu: Gpu,
        renderer: Box<dyn Renderer>,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
    ) -> Self {
        let images = FrameImages::new(&gpu.device, format, width, height);
        Self {
            gpu,
            images,
            renderer,
            scene_images: HashMap::new(),
            next_scene_image: 0,
            counters: Counters::default(),
            check_blits: false,
        }
    }

    /// A headless engine (RGBA8), or `Err(GpuError::NoAdapter)` to skip on.
    pub fn headless(width: u32, height: u32) -> Result<Self, crate::gpu::GpuError> {
        let gpu = Gpu::headless()?;
        Ok(Self::with_format(
            gpu,
            wgpu::TextureFormat::Rgba8Unorm,
            width,
            height,
        ))
    }

    /// An engine presenting to `surface` (frames in the surface's format).
    pub fn for_surface(gpu: Gpu, surface: &PresentSurface) -> Self {
        Self::with_format(
            gpu,
            surface.format(),
            surface.config.width,
            surface.config.height,
        )
    }

    /// Enables the `SHAPELAND_CHECK_BLITS` mode: after every blit-forward,
    /// read both images back and assert the blit-identity invariant
    /// (design/002 loop step 4). Synchronous readback per frame; debug only.
    pub fn set_check_blits(&mut self, on: bool) {
        self.check_blits = on;
    }

    /// The adapter the engine runs on, for logs.
    pub fn adapter_summary(&self) -> String {
        self.gpu.adapter_summary()
    }

    /// The GPU this engine runs on (e.g. for [`PresentSurface::resize`]).
    pub fn gpu(&self) -> &Gpu {
        &self.gpu
    }

    /// Cumulative counters since creation.
    pub fn counters(&self) -> Counters {
        self.counters
    }

    /// Recreates images and renderer at a new size. The loop is reset: the
    /// new textures hold garbage, so the next frame renders in full. Scene
    /// images are kept.
    pub fn resize<const K: usize>(&mut self, fl: &mut FrameLoop<K>, width: u32, height: u32) {
        let (width, height) = (width.max(1), height.max(1));
        self.images = FrameImages::new(&self.gpu.device, self.images.format, width, height);
        self.renderer.resize(&self.gpu, width, height);
        fl.reset();
    }

    /// Executes one frame: advances `fl`, blit-forwards, renders `scene`'s
    /// damaged region, and submits the GPU work. Present separately with
    /// [`Engine::present`].
    pub fn run_frame(
        &mut self,
        fl: &mut FrameLoop<2>,
        scene: &SceneSpec,
        frame_damage: Damage,
    ) -> FrameReport {
        // Solid fills only, which every renderer draws. They are not
        // checked: a shape that is not finite is handed on.
        self.draw(fl, &scene.into(), frame_damage)
    }

    /// Executes one frame as [`run_frame`](Self::run_frame) does, of a scene
    /// that may have images among its items.
    ///
    /// A scene the renderer cannot draw ([`Scene::check`]) is an error, and
    /// then nothing happened: the renderer was not called, `fl` did not
    /// advance and no counter changed. The caller's next damage must still
    /// cover what this frame would have changed.
    pub fn run_scene(
        &mut self,
        fl: &mut FrameLoop<2>,
        scene: &Scene,
        frame_damage: Damage,
    ) -> Result<FrameReport, SceneError> {
        scene.check(self.renderer.image_support(), |id| {
            self.scene_images.get(&id).copied()
        })?;
        Ok(self.draw(fl, scene, frame_damage))
    }

    /// What the renderer can do with an image.
    pub fn image_support(&self) -> ImageSupport {
        self.renderer.image_support()
    }

    /// Makes an image for this engine's scenes from its texels, tightly
    /// packed rows. The caller owns its lifetime: it is held, across a
    /// [`resize`](Self::resize) too, until
    /// [`release_image`](Self::release_image).
    ///
    /// Checked in this order, before the renderer sees anything: the size
    /// against the limits, the kind against
    /// [`image_support`](Self::image_support) (a coverage image needs
    /// [`ImageSupport::Scaled`]), the bytes' length. The renderer may then
    /// refuse the size too.
    pub fn create_image(
        &mut self,
        desc: ImageDesc,
        bytes: &[u8],
    ) -> Result<SceneImageId, ImageError> {
        let ImageDesc {
            width,
            height,
            kind,
        } = desc;
        let sides = 1..=MAX_IMAGE_SIDE;
        // The product cannot overflow once the sides are within bounds.
        if !sides.contains(&width) || !sides.contains(&height) || width * height > MAX_IMAGE_TEXELS
        {
            return Err(ImageError::Size { width, height });
        }
        let support = self.renderer.image_support();
        if kind.needs() > support {
            return Err(ImageError::Unsupported { kind, support });
        }
        check_length(desc, bytes)?;
        let id = SceneImageId(self.next_scene_image);
        self.renderer.put_image(&self.gpu, id, desc, bytes)?;
        self.next_scene_image += 1;
        self.scene_images.insert(id, desc);
        Ok(id)
    }

    /// Gives a held image new texels, all of them, for every later frame;
    /// frames already run keep their pixels. The caller damages every place
    /// the image is drawn ([`ImageItem::damage`](crate::ImageItem::damage)).
    pub fn write_image(&mut self, image: SceneImageId, bytes: &[u8]) -> Result<(), ImageError> {
        let desc = *self
            .scene_images
            .get(&image)
            .ok_or(ImageError::Unknown(image))?;
        check_length(desc, bytes)?;
        self.renderer.put_image(&self.gpu, image, desc, bytes)
    }

    /// Releases an image: a later scene that names it is refused. Frames
    /// already run keep their pixels.
    pub fn release_image(&mut self, image: SceneImageId) -> Result<(), ImageError> {
        self.scene_images
            .remove(&image)
            .ok_or(ImageError::Unknown(image))?;
        self.renderer.drop_image(&self.gpu, image);
        Ok(())
    }

    fn draw(&mut self, fl: &mut FrameLoop<2>, scene: &Scene, frame_damage: Damage) -> FrameReport {
        let mut ops = EngineOps {
            gpu: &self.gpu,
            images: &self.images,
            renderer: self.renderer.as_mut(),
            counters: &mut self.counters,
            check_blits: self.check_blits,
            scene,
            encoder: None,
        };
        let report = fl.frame(&mut ops, frame_damage);
        ops.submit();
        self.counters.frames += 1;
        report
    }

    /// Copies the finished frame to the surface and presents it. Returns
    /// `false` when the surface skipped this frame (outdated/occluded); the
    /// caller just continues, the next frame reconfigures.
    pub fn present(&mut self, surface: &mut PresentSurface, current: ImageId) -> bool {
        use wgpu::CurrentSurfaceTexture as Cst;
        let surface_texture = match surface.surface.get_current_texture() {
            Cst::Success(t) => t,
            Cst::Outdated | Cst::Suboptimal(_) | Cst::Lost => {
                surface.surface.configure(&self.gpu.device, &surface.config);
                return false;
            }
            Cst::Occluded | Cst::Timeout => return false,
            Cst::Validation => panic!("surface validation error"),
        };
        let src = self.images.texture(current);
        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("shapeland present"),
            });
        encoder.copy_texture_to_texture(
            src.as_image_copy(),
            surface_texture.texture.as_image_copy(),
            wgpu::Extent3d {
                width: self.images.width,
                height: self.images.height,
                depth_or_array_layers: 1,
            },
        );
        self.gpu.submit([encoder.finish()]);
        surface_texture.present();
        self.counters.pixels_copied_out +=
            u64::from(self.images.width) * u64::from(self.images.height);
        true
    }

    /// Reads a frame image back to the CPU (tests, goldens, eyeballing).
    pub fn read_image(&self, id: ImageId) -> Pixels {
        read_texture(&self.gpu, self.images.texture(id))
    }
}

/// Whether `bytes` is as long as the texels of an image of `desc`.
fn check_length(desc: ImageDesc, bytes: &[u8]) -> Result<(), ImageError> {
    let expected = desc.width as usize * desc.height as usize * desc.kind.texel_bytes();
    let got = bytes.len();
    if got == expected {
        Ok(())
    } else {
        Err(ImageError::Bytes { expected, got })
    }
}

/// The per-frame [`FrameOps`] implementation over one command encoder.
struct EngineOps<'a> {
    gpu: &'a Gpu,
    images: &'a FrameImages,
    renderer: &'a mut dyn Renderer,
    counters: &'a mut Counters,
    check_blits: bool,
    scene: &'a Scene,
    encoder: Option<wgpu::CommandEncoder>,
}

impl EngineOps<'_> {
    fn bounds(&self) -> PixelRect {
        PixelRect::new(0, 0, self.images.width as i32, self.images.height as i32)
    }

    fn encoder(&mut self) -> &mut wgpu::CommandEncoder {
        self.encoder.get_or_insert_with(|| {
            self.gpu
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("shapeland frame"),
                })
        })
    }

    /// Submits any pending work; the encoder restarts lazily on next use.
    fn submit(&mut self) {
        if let Some(encoder) = self.encoder.take() {
            self.gpu.submit([encoder.finish()]);
        }
    }
}

impl FrameOps for EngineOps<'_> {
    fn blit_forward(&mut self, src: ImageId, dst: ImageId, damage: &Damage) {
        let bounds = self.bounds();
        let src_tex = self.images.texture(src);
        let dst_tex = self.images.texture(dst);
        // The disjoint view makes the pixel counters exact; copying overlap
        // twice would be harmless but would inflate them.
        for r in damage.disjoint(bounds).iter() {
            let origin = wgpu::Origin3d {
                x: r.x0 as u32,
                y: r.y0 as u32,
                z: 0,
            };
            self.counters.pixels_blitted += r.area();
            self.counters.blit_rects += 1;
            let extent = wgpu::Extent3d {
                width: (r.x1 - r.x0) as u32,
                height: (r.y1 - r.y0) as u32,
                depth_or_array_layers: 1,
            };
            self.encoder().copy_texture_to_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: src_tex,
                    mip_level: 0,
                    origin,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyTextureInfo {
                    texture: dst_tex,
                    mip_level: 0,
                    origin,
                    aspect: wgpu::TextureAspect::All,
                },
                extent,
            );
        }
    }

    fn check_blit_identity(&mut self, current: ImageId, one_ago: ImageId) {
        if !self.check_blits {
            return;
        }
        // The invariant is only observable with the blits actually executed.
        self.submit();
        let cur = read_texture(self.gpu, self.images.texture(current));
        let prev = read_texture(self.gpu, self.images.texture(one_ago));
        if let Err(m) = pixels_match(&cur, &prev, "check-blits") {
            panic!("blit-identity invariant violated: {m}");
        }
    }

    fn render(&mut self, dst: ImageId, damage: &Damage) {
        let bounds = self.bounds();
        let d = damage.disjoint(bounds);
        for r in d.iter() {
            self.counters.pixels_rendered += r.area();
            self.counters.render_rects += 1;
        }
        let (width, height) = (self.images.width, self.images.height);
        let view = self.images.view(dst);
        // Split borrows: the encoder must be created before building the
        // target, which borrows it mutably alongside the other fields.
        self.encoder();
        let encoder = self.encoder.as_mut().expect("just created");
        let mut target = RenderTarget {
            gpu: self.gpu,
            encoder,
            view,
            width,
            height,
        };
        self.renderer.render(self.scene, &mut target, damage);
    }
}
