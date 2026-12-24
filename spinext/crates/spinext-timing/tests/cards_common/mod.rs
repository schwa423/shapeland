// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the tests of the cards share (design/022, step e5): a renderer that
//! counts what it is asked, the brute-force blur, and a surface on which a
//! frame drawn from kept images, by its own damage, is compared with the
//! same frame drawn anew.

// Each test file uses a part of this.
#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet};

use shapeland_effects::{Limits, NodeId};
use spinext_core::{
    Color, Error, Fill, FillRule, Frame, ImageDesc, ImageId, ImageKind, Path, PreparedFill,
    RasterId, RasterValue, Rect, Renderer, SurfaceSize, Target, TexelRect, TileSize, Transform,
    prepare,
};
use spinext_cpu::CpuRenderer;
use spinext_timing::cards::shadow::{
    Plan, RoundRect, ShadowFrame, ShadowNode, Shadows, ShapeShadow,
};

/// What a [`Spy`] was asked since it was made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Log {
    pub created: u64,
    pub written: u64,
    pub images_released: u64,
    pub rasterized: u64,
}

/// A renderer that passes every call on to another, counts them, and can
/// be told to hold no images or to fail a write.
pub struct Spy<R> {
    pub inner: R,
    pub log: Log,
    pub images: BTreeMap<ImageId, ImageDesc>,
    pub rasters: BTreeSet<RasterId>,
    /// Whether it holds images at all.
    pub holds_images: bool,
    /// The write after this many more fails, once.
    pub fail_after: Option<u64>,
}

impl<R> Spy<R> {
    pub fn new(inner: R) -> Self {
        Self {
            inner,
            log: Log::default(),
            images: BTreeMap::new(),
            rasters: BTreeSet::new(),
            holds_images: true,
            fail_after: None,
        }
    }
}

impl<R: Renderer> Renderer for Spy<R> {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, Error> {
        let id = self.inner.rasterize(fill)?;
        self.log.rasterized += 1;
        self.rasters.insert(id);
        Ok(id)
    }

    fn rasterize_all(&mut self, fills: &[PreparedFill]) -> Result<Vec<RasterId>, Error> {
        let ids = self.inner.rasterize_all(fills)?;
        self.log.rasterized += ids.len() as u64;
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
        if !self.holds_images {
            return Err(Error::NoImages);
        }
        let id = self.inner.create_image(desc)?;
        assert_eq!(desc.kind, ImageKind::Coverage, "a shadow is one channel");
        self.log.created += 1;
        self.images.insert(id, desc);
        Ok(id)
    }

    fn write_image(&mut self, image: ImageId, rect: TexelRect, bytes: &[u8]) -> Result<(), Error> {
        match &mut self.fail_after {
            Some(0) => {
                self.fail_after = None;
                return Err(Error::UnknownImage { image, paint: None });
            }
            Some(n) => *n -= 1,
            None => {}
        }
        self.inner.write_image(image, rect, bytes)?;
        self.log.written += 1;
        Ok(())
    }

    fn release_image(&mut self, image: ImageId) -> Result<(), Error> {
        self.inner.release_image(image)?;
        self.log.images_released += 1;
        self.images.remove(&image);
        Ok(())
    }
}

/// A raster that covers a surface of `size` when placed at (0, 0).
pub fn cover(r: &mut dyn Renderer, size: SurfaceSize) -> RasterId {
    let (w, h) = (f64::from(size.width), f64::from(size.height));
    let mut path = Path::new();
    path.move_to(0.0, 0.0)
        .line_to(w, 0.0)
        .line_to(w, h)
        .line_to(0.0, h)
        .close();
    let fill = Fill {
        path,
        rule: FillRule::NonZero,
        transform: Transform::IDENTITY,
    };
    r.rasterize(&prepare(&fill).unwrap()).unwrap()
}

/// The frame of `shadows` over `background`, all of it damaged.
pub fn frame_of(
    shadows: &ShadowFrame,
    size: SurfaceSize,
    background: Color,
    cover: RasterId,
) -> Frame {
    let mut frame = Frame::new(size, background);
    for item in shadows.items.iter().flatten() {
        item.push(&mut frame, cover);
    }
    frame
}

/// A surface that shadows are drawn on frame after frame.
pub struct Desk {
    pub r: Spy<CpuRenderer>,
    pub shadows: Shadows,
    pub size: SurfaceSize,
    pub limits: Limits,
    pub target: Target,
    cover: RasterId,
}

/// What every [`Desk`] is cleared to: no shadow leaves it as it is.
pub const PAPER: Color = Color::new(240, 236, 220, 255);

impl Desk {
    pub fn new(size: SurfaceSize, limits: Limits) -> Self {
        let mut r = Spy::new(CpuRenderer::new());
        let cover = cover(&mut r, size);
        Self {
            r,
            shadows: Shadows::new(size, limits),
            size,
            limits,
            target: Target::filled(size, PAPER),
            cover,
        }
    }

    /// Takes `nodes` through a frame, draws only its damage onto what the
    /// frames before left, at the smallest tile, and compares all of the
    /// surface with a drawing by a renderer that never saw another frame.
    ///
    /// Catches: whatever is kept and not what would be made; damage that
    /// misses a pixel.
    pub fn show(&mut self, nodes: &[ShadowNode], what: &str) -> ShadowFrame {
        let shown = self
            .shadows
            .frame(&mut self.r, nodes)
            .unwrap_or_else(|e| panic!("{what}: {e}"));
        assert_eq!(shown.items.len(), nodes.len(), "{what}: an item a node");
        let mut frame = frame_of(&shown, self.size, PAPER, self.cover);
        frame.damage.clone_from(&shown.damage);
        self.r
            .render(&frame, TileSize::T4, &mut self.target)
            .unwrap_or_else(|e| panic!("{what}: {e:?}"));
        let anew = drawn_anew(nodes, self.size, self.limits);
        if let Some(i) =
            (0..anew.as_bytes().len()).find(|&i| anew.as_bytes()[i] != self.target.as_bytes()[i])
        {
            let at = i as u32 / 4;
            panic!(
                "{what}: pixel ({}, {}) is {}, drawn anew {}",
                at % self.size.width,
                at / self.size.width,
                self.target.as_bytes()[i],
                anew.as_bytes()[i]
            );
        }
        shown
    }
}

/// `nodes` drawn whole by a renderer and a record that hold nothing.
pub fn drawn_anew(nodes: &[ShadowNode], size: SurfaceSize, limits: Limits) -> Target {
    let mut r = CpuRenderer::new();
    let cover = cover(&mut r, size);
    let shown = Shadows::new(size, limits).frame(&mut r, nodes).unwrap();
    let mut target = Target::filled(size, PAPER);
    r.render(
        &frame_of(&shown, size, PAPER, cover),
        TileSize::T16,
        &mut target,
    )
    .unwrap();
    target
}

/// The part of `r` inside `s`.
pub fn meet(r: Rect, s: Rect) -> Rect {
    Rect::new(
        r.x0.max(s.x0),
        r.y0.max(s.y0),
        r.x1.min(s.x1),
        r.y1.min(s.y1),
    )
}

/// Whether every pixel of `r` is in one of `outer`.
pub fn is_within(r: Rect, outer: &[Rect]) -> bool {
    (r.y0..r.y1).all(|y| (r.x0..r.x1).all(|x| outer.iter().any(|o| o.contains(x, y))))
}

/// A shadow at rest in the middle of a small surface.
pub fn node(id: u64) -> ShadowNode {
    ShadowNode {
        node: NodeId(id),
        shadow: ShapeShadow {
            caster: RoundRect {
                size: [60.0, 40.0],
                radius: 8.0,
            },
            offset: [0.0, 6.0],
            sigma: 4.0,
            color: Color::new(0, 0, 0, 160),
        },
        position: [50.25, 40.5],
        scale: 1.0,
        opacity: 255,
        clip: Rect::new(0, 0, 1 << 20, 1 << 20),
    }
}

/// The plan of a node that has one.
pub fn plan(n: &ShadowNode) -> Plan {
    Plan::new(&n.shadow, n.position, n.scale).expect("a caster with area")
}

/// Steele, Lea and Flood's splitmix64.
pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// One of 0..n.
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    /// From `a` to `b`.
    pub fn from(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// A rounded rectangle on a surface, in pixels.
#[derive(Clone, Copy, Debug)]
pub struct Outline {
    pub at: [f64; 2],
    pub size: [f64; 2],
    pub radius: f64,
}

/// The reference: the outline's inside, 1, and its outside, 0, times a
/// Gaussian of `sigma` pixels, integrated in f64 by brute force and read at
/// the centres of every `step`-th pixel of every `step`-th row of a surface
/// of `w` × `h`, row by row.
///
/// The inside is cut into thin strips across. Along a strip the Gaussian's
/// integral is read from a table summed from the density alone; the strips
/// are added up by the midpoint rule. In the corners the strips are equal
/// steps of the angle, so that a corner's vertical tangent is no
/// singularity. `fineness` is the strips to a sigma.
pub fn gaussian(
    o: &Outline,
    sigma: f64,
    [w, h]: [usize; 2],
    step: usize,
    fineness: f64,
) -> Vec<f64> {
    /// Where the density is cut, in sigma: below 1e-16 of the whole.
    const TAIL: f64 = 8.5;
    /// Table entries to a sigma.
    const TABLE: usize = 512;
    let density = |z: f64| (-0.5 * z * z).exp() / (2.0 * std::f64::consts::PI).sqrt();
    // Simpson's rule over each entry's width.
    let entries = (2.0 * TAIL) as usize * TABLE;
    let d = 1.0 / TABLE as f64;
    let mut table = vec![0.0];
    let mut sum = 0.0;
    for i in 0..entries {
        let z = -TAIL + i as f64 * d;
        sum += d / 6.0 * (density(z) + 4.0 * density(z + 0.5 * d) + density(z + d));
        table.push(sum);
    }
    let up_to = |z: f64| {
        let at = ((z + TAIL) / d).clamp(0.0, entries as f64);
        let i = (at as usize).min(entries - 1);
        table[i] + (at - i as f64) * (table[i + 1] - table[i])
    };

    // (the strip's middle, its height, its ends).
    let ([x0, y0], [sw, sh], r) = (o.at, o.size, o.radius);
    let mut strips: Vec<(f64, f64, f64, f64)> = Vec::new();
    let straight = sh - 2.0 * r;
    let n = (fineness * straight / sigma).ceil() as usize;
    for i in 0..n {
        let dy = straight / n as f64;
        strips.push((y0 + r + (i as f64 + 0.5) * dy, dy, x0, x0 + sw));
    }
    if r > 0.0 {
        let quarter = std::f64::consts::FRAC_PI_2;
        let n = (fineness * quarter * r / sigma).ceil().max(64.0) as usize;
        for i in 0..n {
            // The angle from the corner's tangent on the side to the one on
            // the top or the bottom.
            let (sin, cos) = ((i as f64 + 0.5) / n as f64 * quarter).sin_cos();
            let (away, dy) = (r * (1.0 - cos), r * cos * quarter / n as f64);
            let (top, bottom) = (y0 + r - r * sin, y0 + sh - r + r * sin);
            strips.push((top, dy, x0 + away, x0 + sw - away));
            strips.push((bottom, dy, x0 + away, x0 + sw - away));
        }
    }

    let centres = |n: usize| (0..n).step_by(step).map(|i| i as f64 + 0.5);
    let columns: Vec<f64> = centres(w).collect();
    let mut out = vec![0.0; columns.len() * h.div_ceil(step)];
    for (y, dy, from, to) in strips {
        let along: Vec<f64> = columns
            .iter()
            .map(|x| up_to((to - x) / sigma) - up_to((from - x) / sigma))
            .collect();
        for (row, cy) in out.chunks_exact_mut(columns.len()).zip(centres(h)) {
            let z = (cy - y) / sigma;
            if z.abs() < TAIL {
                let weight = density(z) / sigma * dy;
                for (v, a) in row.iter_mut().zip(&along) {
                    *v += weight * a;
                }
            }
        }
    }
    out
}
