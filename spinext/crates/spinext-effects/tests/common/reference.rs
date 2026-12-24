// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Content to blur, and the blur it is held against: a Gaussian summed in
//! f64 over the content rendered at full size.

use spinext_core::{
    Color, Fill, Frame, ImageId, ImageKind, Instance, Rect, Renderer, SurfaceSize, Target,
    TileSize, prepare,
};
use spinext_cpu::CpuRenderer;
use spinext_testkit::multiapp::TextSource;
use spinext_testkit::scene::fill_bounds;
use spinext_testkit::textpage::{PageConfig, Placement, TextPage};

use super::{Rig, join, moved, polygon, slab};

/// Fills with their places and colours, back to front.
#[derive(Clone)]
pub struct Picture {
    pub fills: Vec<Fill>,
    /// (fill, place, colour).
    pub items: Vec<(usize, [i32; 2], Color)>,
}

/// The width and height of what each [`Picture`] below fills.
pub const PICTURE: [u32; 2] = [256, 192];

impl Picture {
    /// Text on nothing, white and in colours, on `size` pixels.
    pub fn text([width, height]: [u32; 2]) -> Self {
        let mut page = TextPage::new(PageConfig {
            size: SurfaceSize::new(width, height),
            em_px: 15.0,
            line_height: 21,
            margin: 6,
            glyphs: None,
            extra_lines: 0,
            text: TextSource::Synthetic,
            seed: 6,
        })
        .unwrap();
        let (scene, _) = page.scene(Placement::Glyph { phases: 4 }, 0.0, 1);
        let ids: Vec<_> = scene.fills.keys().copied().collect();
        let place = |id| ids.binary_search(&id).unwrap();
        // The first instance is the page itself.
        let items = scene.frame.instances.iter().skip(1).enumerate();
        let ink = |i: usize| match i / 40 % 3 {
            0 => Color::WHITE,
            1 => Color::new(250, 60, 20, 255),
            _ => Color::new(20, 90, 200, 200),
        };
        Self {
            items: items
                .map(|(i, g)| (place(g.fill), [g.dx, g.dy], ink(i)))
                .collect(),
            fills: scene.fills.values().map(|f| (**f).clone()).collect(),
        }
    }

    /// Lines one pixel wide, on and between the pixels: across, down and
    /// slanted, close and far apart.
    pub fn strokes() -> Self {
        let [w, h] = PICTURE.map(f64::from);
        let mut fills = Vec::new();
        for i in 0..12 {
            let at = 3.0 + f64::from(i * i) * 0.8;
            fills.push(slab([at, 2.0, at + 1.0, h - 2.0]));
            fills.push(slab([2.0, at + 0.4, w - 2.0, at + 1.4]));
        }
        for i in 0..8 {
            let at = 130.0 + 14.0 * f64::from(i);
            fills.push(polygon(&[
                [at, 10.0],
                [at + 1.1, 10.0],
                [at - 59.0, 180.0],
                [at - 60.1, 180.0],
            ]));
        }
        let color = |i: usize| match i % 3 {
            0 => Color::WHITE,
            1 => Color::new(255, 120, 0, 255),
            _ => Color::new(0, 200, 90, 255),
        };
        let items = (0..fills.len()).map(|i| (i, [0, 0], color(i))).collect();
        Self { fills, items }
    }

    /// A ramp a level a pixel, one channel the other way, with sharp ends.
    pub fn ramp() -> Self {
        let column = slab([0.0, 0.0, 1.0, f64::from(PICTURE[1])]);
        let color = |x: u8| Color::new(x, 255 - x, x / 2, 255);
        Self {
            fills: vec![column],
            items: (0..=255)
                .map(|x: u8| (0, [i32::from(x), 0], color(x)))
                .collect(),
        }
    }

    /// The pixels it may touch.
    pub fn bounds(&self) -> Rect {
        let each: Vec<Rect> = self.fills.iter().map(|f| fill_bounds(f).unwrap()).collect();
        let items = self.items.iter().map(|(i, at, _)| moved(each[*i], *at));
        items.fold(Rect::new(0, 0, 0, 0), join)
    }

    /// Its instances from `at`, with a raster for each fill on `r`.
    pub fn instances(&self, r: &mut dyn Renderer, at: [i32; 2]) -> Vec<Instance> {
        let fills: Vec<_> = self.fills.iter().map(|f| prepare(f).unwrap()).collect();
        let rasters = r.rasterize_all(&fills).unwrap();
        let everywhere = Rect::new(-(1 << 20), -(1 << 20), 1 << 20, 1 << 20);
        let items = self.items.iter().map(|(i, [x, y], color)| Instance {
            raster: rasters[*i],
            dx: x + at[0],
            dy: y + at[1],
            color: *color,
            opacity: 255,
            clip: everywhere,
            group: 0,
        });
        items.collect()
    }

    /// It rendered at full size over nothing: the pixels of `area`, four
    /// bytes each.
    pub fn at_full_size(&self, area: Rect) -> Vec<u8> {
        let size = SurfaceSize::new((area.x1 - area.x0) as u32, (area.y1 - area.y0) as u32);
        let mut r = CpuRenderer::new();
        let mut frame = Frame::new(size, Color::TRANSPARENT);
        frame.instances = self.instances(&mut r, [-area.x0, -area.y0]);
        let mut target = Target::new(size);
        r.render(&frame, TileSize::T16, &mut target).unwrap();
        target.into_bytes()
    }

    /// It rendered by the passes into a new image of `size` whose first
    /// pixel is the content's pixel `at`.
    pub fn fragment(&self, rig: &mut Rig, at: [i32; 2], size: [u32; 2]) -> ImageId {
        let image = rig.image(size, ImageKind::Color);
        let mut frame = Frame::new(SurfaceSize::new(size[0], size[1]), Color::TRANSPARENT);
        frame.instances = rig.with(|on| self.instances(on.renderer(), at.map(|v| -v)));
        rig.with(|on| on.render_fragment(&frame, image)).unwrap();
        image
    }
}

/// The weights of the pixels `from`, `from` + 1 and so on, `n` of them, in
/// a Gaussian of `sigma` about the centre of pixel `at`. All pixels there
/// are have weight 1 together.
pub fn weights(at: i32, sigma: f64, from: i32, n: usize) -> Vec<f64> {
    let density = |i: i32| (-0.5 * (f64::from(i) / sigma).powi(2)).exp();
    let tail = (9.0 * sigma).ceil() as i32;
    let whole: f64 = (-tail..=tail).map(density).sum();
    let weight = |i: usize| density(from + i as i32 - at) / whole;
    (0..n).map(weight).collect()
}

/// The blur of `pixels`, those of `area` with nothing around them, at the
/// pixels whose x and y are in `columns` and `rows`: row by row, four
/// channels each.
pub fn gaussian(
    pixels: &[u8],
    area: Rect,
    sigma: [f64; 2],
    columns: &[i32],
    rows: &[i32],
) -> Vec<[f64; 4]> {
    let (w, h) = ((area.x1 - area.x0) as usize, (area.y1 - area.y0) as usize);
    // Along x first: `h` rows of a value a column.
    let mut across = vec![[0.0; 4]; columns.len() * h];
    for (i, x) in columns.iter().enumerate() {
        let weights = weights(*x, sigma[0], area.x0, w);
        for (y, row) in pixels.chunks_exact(4 * w).enumerate() {
            let sum = &mut across[y * columns.len() + i];
            for (pixel, weight) in row.as_chunks::<4>().0.iter().zip(&weights) {
                for c in 0..4 {
                    sum[c] += weight * f64::from(pixel[c]);
                }
            }
        }
    }
    let mut out = Vec::with_capacity(columns.len() * rows.len());
    for y in rows {
        let weights = weights(*y, sigma[1], area.y0, h);
        for i in 0..columns.len() {
            let mut sum = [0.0; 4];
            for (y, weight) in weights.iter().enumerate() {
                let v = across[y * columns.len() + i];
                for c in 0..4 {
                    sum[c] += weight * v[c];
                }
            }
            out.push(sum);
        }
    }
    out
}
