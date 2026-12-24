// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the tests of the effects share (design/022, step e6): a renderer
//! with its passes, each watched; content; the reference blur in f64; and a
//! desk on which each frame, drawn from what is kept and by its own damage,
//! is compared with the same frame made with nothing kept (P8).
//!
//! [`cases`] holds the tests themselves, for any renderer.

// Each test file uses a part of this.
#![allow(dead_code)]

pub mod cases;
pub mod desk;
pub mod reference;

use std::collections::{BTreeMap, BTreeSet};

use spinext_core::{
    Color, Error, Fill, FillRule, Frame, ImageDesc, ImageId, ImageKind, Instance, Paint, Path,
    PreparedFill, RasterId, RasterValue, Rect, Renderer, SurfaceSize, Target, TexelRect, TileSize,
    Transform, grow_damage, prepare,
};
use spinext_cpu::CpuRenderer;
#[cfg(target_os = "macos")]
use spinext_effects::MetalPasses;
use spinext_effects::{BlurJob, CopyJob, CpuPasses, FRAGMENT_TILE, PassLog, Passes, ShadowJob};
#[cfg(target_os = "macos")]
use spinext_metal::renderer::MetalRenderer;
use spinext_simd::SimdRenderer;

/// A renderer that knows what it was asked to hold.
pub struct Spy {
    inner: Box<dyn Renderer>,
    pub images: BTreeMap<ImageId, ImageDesc>,
    pub rasters: BTreeSet<RasterId>,
}

impl Spy {
    fn new(inner: impl Renderer + 'static) -> Self {
        Self {
            inner: Box::new(inner),
            images: BTreeMap::new(),
            rasters: BTreeSet::new(),
        }
    }
}

impl Renderer for Spy {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, Error> {
        let id = self.inner.rasterize(fill)?;
        self.rasters.insert(id);
        Ok(id)
    }

    fn rasterize_all(&mut self, fills: &[PreparedFill]) -> Result<Vec<RasterId>, Error> {
        let ids = self.inner.rasterize_all(fills)?;
        self.rasters.extend(&ids);
        Ok(ids)
    }

    fn release(&mut self, raster: RasterId) -> Result<(), Error> {
        self.rasters.remove(&raster);
        self.inner.release(raster)
    }

    fn raster_value(&mut self, raster: RasterId) -> Result<RasterValue, Error> {
        self.inner.raster_value(raster)
    }

    fn render(&mut self, frame: &Frame, tile: TileSize, target: &mut Target) -> Result<(), Error> {
        self.inner.render(frame, tile, target)
    }

    fn create_image(&mut self, desc: ImageDesc) -> Result<ImageId, Error> {
        let id = self.inner.create_image(desc)?;
        self.images.insert(id, desc);
        Ok(id)
    }

    fn write_image(&mut self, image: ImageId, rect: TexelRect, bytes: &[u8]) -> Result<(), Error> {
        self.inner.write_image(image, rect, bytes)
    }

    fn release_image(&mut self, image: ImageId) -> Result<(), Error> {
        self.inner.release_image(image)?;
        self.images.remove(&image);
        Ok(())
    }
}

/// What was asked of the passes, counted from the calls and not by the
/// passes, and a call that can be told to fail.
#[derive(Clone, Copy, Debug, Default)]
pub struct Watch {
    pub renders: u64,
    /// Tiles of [`FRAGMENT_TILE`] written, each once a render.
    pub tiles: u64,
    /// Instances in the fragments rendered.
    pub fragment_items: u64,
    pub halvings: u64,
    pub blurs: u64,
    pub shadow_passes: u64,
    /// The call after this many more fails, once: a call of any pass that
    /// has something to do.
    pub fail_after: Option<u32>,
}

/// The passes, with a [`Watch`] on them.
struct Watched<'a, P> {
    inner: P,
    watch: &'a mut Watch,
}

impl<P> Watched<'_, P> {
    fn may_fail(&mut self) -> Result<(), Error> {
        match &mut self.watch.fail_after {
            Some(0) => {
                self.watch.fail_after = None;
                // Any but `NoImages`, which has a meaning of its own.
                Err(Error::InvalidLevel)
            }
            Some(n) => {
                *n -= 1;
                Ok(())
            }
            None => Ok(()),
        }
    }
}

impl<P: Passes> Passes for Watched<'_, P> {
    fn renderer(&mut self) -> &mut dyn Renderer {
        self.inner.renderer()
    }

    fn render_fragment(&mut self, frame: &Frame, input: ImageId) -> Result<(), Error> {
        self.may_fail()?;
        let tile = FRAGMENT_TILE.pixels() as i32;
        let mut tiles = BTreeSet::new();
        for r in grow_damage(&frame.damage, FRAGMENT_TILE, frame.size) {
            for y in r.y0 / tile..(r.y1 + tile - 1) / tile {
                tiles.extend((r.x0 / tile..(r.x1 + tile - 1) / tile).map(|x| (x, y)));
            }
        }
        self.watch.renders += u64::from(!tiles.is_empty());
        self.watch.tiles += tiles.len() as u64;
        self.watch.fragment_items += frame.instances.len() as u64;
        self.inner.render_fragment(frame, input)
    }

    fn blur(&mut self, job: &BlurJob) -> Result<(), Error> {
        if job.texels.iter().any(|t| !t.0.is_empty()) {
            self.may_fail()?;
            self.watch.halvings += u64::from(job.kernel.level);
            self.watch.blurs += 2;
        }
        self.inner.blur(job)
    }

    fn copy(&mut self, jobs: &[CopyJob]) -> Result<(), Error> {
        if !jobs.is_empty() {
            self.may_fail()?;
        }
        self.inner.copy(jobs)
    }

    fn shadows(&mut self, jobs: &[ShadowJob]) -> Result<(), Error> {
        if !jobs.is_empty() {
            self.may_fail()?;
            self.watch.shadow_passes += 1;
        }
        self.inner.shadows(jobs)
    }

    fn release_scratch(&mut self) {
        self.inner.release_scratch();
    }

    fn release_image(&mut self, image: ImageId) -> Result<(), Error> {
        self.inner.release_image(image)
    }

    fn log(&self) -> PassLog {
        self.inner.log()
    }
}

enum Kind {
    Portable(Box<Spy>, CpuPasses),
    #[cfg(target_os = "macos")]
    Metal(Box<MetalRenderer>, Box<MetalPasses>),
}

/// A renderer and its passes.
pub struct Rig {
    kind: Kind,
    pub watch: Watch,
}

/// A new [`Rig`].
pub type Make = fn() -> Rig;

/// `cpu` with the passes in plain Rust.
pub fn cpu() -> Rig {
    Rig::portable(CpuRenderer::new())
}

/// `simd` with the passes in plain Rust.
pub fn simd() -> Rig {
    Rig::portable(SimdRenderer::new())
}

/// `metal` with the passes on the GPU.
#[cfg(target_os = "macos")]
pub fn metal() -> Rig {
    let mut r = MetalRenderer::new().expect("a Metal device");
    let passes = MetalPasses::new(&mut r).expect("the kernels compile");
    Rig {
        kind: Kind::Metal(Box::new(r), Box::new(passes)),
        watch: Watch::default(),
    }
}

impl Rig {
    fn portable(r: impl Renderer + 'static) -> Self {
        Self {
            kind: Kind::Portable(Box::new(Spy::new(r)), CpuPasses::new()),
            watch: Watch::default(),
        }
    }

    /// Whether the passes run on a GPU.
    pub fn is_gpu(&self) -> bool {
        !matches!(self.kind, Kind::Portable(..))
    }

    /// The images and rasters held, where they are watched.
    pub fn holds(&self) -> Option<(usize, usize)> {
        match &self.kind {
            Kind::Portable(r, _) => Some((r.images.len(), r.rasters.len())),
            #[cfg(target_os = "macos")]
            Kind::Metal(..) => None,
        }
    }

    /// Calls `f` with the passes on their renderer.
    pub fn with<T>(&mut self, f: impl FnOnce(&mut dyn Passes) -> T) -> T {
        let watch = &mut self.watch;
        match &mut self.kind {
            Kind::Portable(r, passes) => f(&mut Watched {
                inner: passes.on(&mut **r),
                watch,
            }),
            #[cfg(target_os = "macos")]
            Kind::Metal(r, passes) => f(&mut Watched {
                inner: passes.on(r),
                watch,
            }),
        }
    }

    pub fn log(&mut self) -> PassLog {
        self.with(|on| on.log())
    }

    pub fn raster(&mut self, fill: &Fill) -> RasterId {
        let fill = prepare(fill).expect("a fill within the limits");
        self.with(|on| on.renderer().rasterize(&fill)).unwrap()
    }

    pub fn release(&mut self, raster: RasterId) {
        self.with(|on| on.renderer().release(raster)).unwrap();
    }

    pub fn image(&mut self, [width, height]: [u32; 2], kind: ImageKind) -> ImageId {
        let desc = ImageDesc {
            width,
            height,
            kind,
        };
        self.with(|on| on.renderer().create_image(desc)).unwrap()
    }

    pub fn release_image(&mut self, image: ImageId) {
        self.with(|on| on.release_image(image)).unwrap();
    }

    /// `frame` drawn by its damage into `target`.
    pub fn render(&mut self, frame: &Frame, tile: TileSize, target: &mut Target) {
        self.with(|on| on.renderer().render(frame, tile, target))
            .unwrap();
    }

    /// The texels of an image of `size`, row by row, a coverage in each of
    /// four bytes. They are read by drawing the image unenlarged over black
    /// and over white, which tells alpha.
    pub fn texels(&mut self, image: ImageId, size: [u32; 2]) -> Vec<[u8; 4]> {
        let [width, height] = size;
        let surface = SurfaceSize::new(width, height);
        let cover = self.raster(&slab([0.0, 0.0, f64::from(width), f64::from(height)]));
        let [black, white] = [Color::new(0, 0, 0, 255), Color::WHITE].map(|background| {
            let mut frame = Frame::new(surface, background);
            frame.instances.push(Instance {
                raster: cover,
                dx: 0,
                dy: 0,
                color: Color::WHITE,
                opacity: 255,
                clip: Rect::of_surface(surface),
                group: 0,
            });
            frame.paints.push(Paint {
                instance: 0,
                image,
                source: TexelRect::new(0, 0, width, height),
                ax: 0,
                ay: 0,
                m: 0,
                opaque: false,
            });
            let mut target = Target::new(surface);
            self.render(&frame, TileSize::T16, &mut target);
            target.into_bytes()
        });
        self.release(cover);
        let texel = |(b, w): (&[u8; 4], &[u8; 4])| [b[0], b[1], b[2], 255 - (w[0] - b[0])];
        let pixels = black
            .as_chunks::<4>()
            .0
            .iter()
            .zip(white.as_chunks::<4>().0);
        pixels.map(texel).collect()
    }
}

/// The box (x0, y0, x1, y1).
pub fn slab([x0, y0, x1, y1]: [f64; 4]) -> Fill {
    polygon(&[[x0, y0], [x1, y0], [x1, y1], [x0, y1]])
}

/// A polygon.
pub fn polygon(points: &[[f64; 2]]) -> Fill {
    let mut path = Path::new();
    path.move_to(points[0][0], points[0][1]);
    for [x, y] in &points[1..] {
        path.line_to(*x, *y);
    }
    path.close();
    Fill {
        path,
        rule: FillRule::NonZero,
        transform: Transform::IDENTITY,
    }
}

/// The pixels in both.
pub fn meet(r: Rect, s: Rect) -> Rect {
    Rect::new(
        r.x0.max(s.x0),
        r.y0.max(s.y0),
        r.x1.min(s.x1),
        r.y1.min(s.y1),
    )
}

/// `r` moved.
pub fn moved(r: Rect, [x, y]: [i32; 2]) -> Rect {
    Rect::new(r.x0 + x, r.y0 + y, r.x1 + x, r.y1 + y)
}

/// The least rect that holds both; an empty one holds nothing.
pub fn join(r: Rect, s: Rect) -> Rect {
    if r.is_empty() {
        return s;
    }
    if s.is_empty() {
        return r;
    }
    Rect::new(
        r.x0.min(s.x0),
        r.y0.min(s.y0),
        r.x1.max(s.x1),
        r.y1.max(s.y1),
    )
}
