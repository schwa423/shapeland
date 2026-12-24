// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The passes in plain Rust: the reference the GPU's are held against, and
//! the passes of `cpu` and `simd`. Written to be read, not to be fast.
//!
//! No renderer gives an image's texels back, so what is rendered into an
//! image or computed for one is kept here as well, until the image is
//! released.

use std::collections::{BTreeMap, BTreeSet};

use shapeland_damage::PixelRect;
use spinext_core::{
    Error, Frame, ImageId, Rect, Renderer, SurfaceSize, Target, TexelRect, grow_damage,
};

use crate::coverage::{Outline, blurred};
use crate::geometry::{BlurStages, Stage, grown_scratch};
use crate::{BlurJob, CopyJob, FRAGMENT_TILE, PassLog, Passes, ShadowJob};

/// What the CPU form of the passes keeps for one renderer.
#[derive(Debug, Default)]
pub struct CpuPasses {
    log: PassLog,
    /// The texels of the colour images that were written here.
    texels: BTreeMap<ImageId, Target>,
}

impl CpuPasses {
    /// Holds nothing.
    pub fn new() -> Self {
        Self::default()
    }

    /// The passes on `r`, which every call must be given.
    pub fn on<'a>(&'a mut self, r: &'a mut dyn Renderer) -> OnCpu<'a> {
        OnCpu { passes: self, r }
    }
}

/// [`CpuPasses`] on their renderer.
pub struct OnCpu<'a> {
    passes: &'a mut CpuPasses,
    r: &'a mut dyn Renderer,
}

/// Four channels, 0 to 255 each.
type Value = [f32; 4];

/// The scratch of one pass.
struct Scratch {
    over: PixelRect,
    values: Vec<Value>,
}

impl Scratch {
    /// What `value` gives for each texel of `stage`.
    fn of(stage: &Stage, value: impl Fn(i32, i32) -> Value) -> Self {
        let over = stage.over;
        let mut values = vec![[0.0; 4]; over.area() as usize];
        for (x, y) in stage.rects.iter().flat_map(|r| texels_of(*r)) {
            values[index(over, x, y).expect("a stage holds its rects")] = value(x, y);
        }
        Self { over, values }
    }

    fn at(&self, x: i32, y: i32) -> Value {
        index(self.over, x, y).map_or([0.0; 4], |i| self.values[i])
    }
}

/// The texels of `r`, row by row.
fn texels_of(r: PixelRect) -> impl Iterator<Item = (i32, i32)> {
    (r.y0..r.y1).flat_map(move |y| (r.x0..r.x1).map(move |x| (x, y)))
}

/// Where texel (x, y) is in the rows of `over`, if it is in it.
fn index(over: PixelRect, x: i32, y: i32) -> Option<usize> {
    let inside = x >= over.x0 && x < over.x1 && y >= over.y0 && y < over.y1;
    inside.then(|| (y - over.y0) as usize * over.width() as usize + (x - over.x0) as usize)
}

/// The sum of the texels up to `weights.len() - 1` away on both sides, `at`
/// giving the one so far away.
fn weighted(weights: &[f32], at: impl Fn(i32) -> Value) -> Value {
    let reach = weights.len() as i32 - 1;
    let mut sum = [0.0; 4];
    for k in -reach..=reach {
        let weight = weights[k.unsigned_abs() as usize];
        for (sum, v) in sum.iter_mut().zip(at(k)) {
            *sum += weight * v;
        }
    }
    sum
}

/// `rect` as the texels of an image to write.
fn to_write(rect: PixelRect) -> TexelRect {
    let [u0, v0, u1, v1] = [rect.x0, rect.y0, rect.x1, rect.y1].map(|v| v as u32);
    TexelRect::new(u0, v0, u1, v1)
}

impl OnCpu<'_> {
    /// The size of an image that the renderer holds. It is told only in the
    /// refusal of a write, here one of no texels, which changes nothing.
    fn size_of(&mut self, image: ImageId) -> Result<SurfaceSize, Error> {
        match self.r.write_image(image, TexelRect::new(0, 0, 0, 0), &[]) {
            Err(Error::TexelRectOutOfImage { width, height, .. }) => {
                Ok(SurfaceSize::new(width, height))
            }
            Err(e) => Err(e),
            Ok(()) => unreachable!("R7: a write of no texels is refused"),
        }
    }

    /// Writes `bytes` to the texels `rect` of `image`, on the renderer and
    /// here.
    fn write(&mut self, image: ImageId, rect: TexelRect, bytes: &[u8]) -> Result<(), Error> {
        self.r.write_image(image, rect, bytes)?;
        let size = self.size_of(image)?;
        let held = self.passes.texels.entry(image);
        let held = held.or_insert_with(|| Target::new(size));
        let row = 4 * (rect.u1 - rect.u0) as usize;
        for (y, from) in (rect.v0..).zip(bytes.chunks_exact(row)) {
            let start = 4 * (y as usize * size.width as usize + rect.u0 as usize);
            held.as_bytes_mut()[start..start + row].copy_from_slice(from);
        }
        Ok(())
    }

    /// The texels held of `image`.
    fn held(&self, image: ImageId) -> Result<&Target, Error> {
        let held = self.passes.texels.get(&image);
        held.ok_or(Error::UnknownImage { image, paint: None })
    }
}

/// How many tiles `frame`'s damage writes.
pub(crate) fn tiles(frame: &Frame) -> u64 {
    let side = FRAGMENT_TILE.pixels() as i32;
    let tiles = |r: Rect| {
        let columns = r.x0 / side..(r.x1 + side - 1) / side;
        let rows = r.y0 / side..(r.y1 + side - 1) / side;
        rows.flat_map(move |y| columns.clone().map(move |x| (x, y)))
    };
    let damage = grow_damage(&frame.damage, FRAGMENT_TILE, frame.size);
    let each_once: BTreeSet<(i32, i32)> = damage.into_iter().flat_map(tiles).collect();
    each_once.len() as u64
}

impl Passes for OnCpu<'_> {
    fn renderer(&mut self) -> &mut dyn Renderer {
        self.r
    }

    fn render_fragment(&mut self, frame: &Frame, input: ImageId) -> Result<(), Error> {
        let size = self.size_of(input)?;
        if size != frame.size {
            return Err(Error::ImageSizeMismatch {
                image: input,
                width: size.width,
                height: size.height,
                frame: frame.size,
            });
        }
        let tiles = tiles(frame);
        if tiles == 0 {
            return Ok(());
        }
        let held = self.passes.texels.entry(input);
        let target = held.or_insert_with(|| Target::new(size));
        self.r.render(frame, FRAGMENT_TILE, target)?;
        self.passes.log.fragment_renders += 1;
        self.passes.log.fragment_tiles += tiles;
        Ok(())
    }

    fn blur(&mut self, job: &BlurJob) -> Result<(), Error> {
        let Some(stages) = BlurStages::new(job) else {
            return Ok(());
        };
        let input = self.held(job.input)?;
        let [x, y] = job.input_at.map(|v| v << job.kernel.level);
        let [w, h] = [input.size().width, input.size().height].map(|v| v as i32);
        let pixels = PixelRect::new(x, y, x + w, y + h);
        let pixel = |x: i32, y: i32| {
            index(pixels, x, y).map_or([0.0; 4], |i| {
                let bytes = &input.as_bytes()[4 * i..][..4];
                std::array::from_fn(|c| f32::from(bytes[c]))
            })
        };

        let read = |halved: &Option<Scratch>, x: i32, y: i32| match halved {
            Some(scratch) => scratch.at(x, y),
            None => pixel(x, y),
        };
        let mut halved = None;
        for stage in &stages.halved {
            let mean = |x: i32, y: i32| {
                let [a, b] = [0, 1].map(|j| [0, 1].map(|i| read(&halved, 2 * x + i, 2 * y + j)));
                std::array::from_fn(|c| 0.25 * (a[0][c] + a[1][c] + b[0][c] + b[1][c]))
            };
            halved = Some(Scratch::of(stage, mean));
        }
        let [across, down] = &stages.weights;
        let first = Scratch::of(&stages.first, |x, y| {
            weighted(across, |k| read(&halved, x + k, y))
        });
        let [ox, oy] = job.output_at;
        let mut written = Vec::new();
        for r in &stages.second.rects {
            let blurred = texels_of(*r).map(|(x, y)| weighted(down, |k| first.at(x, y + k)));
            // `as` clamps to a byte.
            let bytes: Vec<u8> = blurred.flatten().map(|v| (v + 0.5) as u8).collect();
            let rect = PixelRect::new(r.x0 - ox, r.y0 - oy, r.x1 - ox, r.y1 - oy);
            written.push((to_write(rect), bytes));
        }
        for (rect, bytes) in written {
            self.write(job.output, rect, &bytes)?;
        }
        let log = &mut self.passes.log;
        log.halvings += stages.halved.len() as u64;
        log.blurs += 2;
        log.scratch_bytes = grown_scratch(log.scratch_bytes, stages.scratch_bytes());
        Ok(())
    }

    fn copy(&mut self, jobs: &[CopyJob]) -> Result<(), Error> {
        if jobs.is_empty() {
            return Ok(());
        }
        for job in jobs {
            let TexelRect { u0, v0, u1, v1 } = job.source;
            let from = self.held(job.from)?;
            let width = from.size().width as usize;
            let row = |y: u32| {
                let start = y as usize * width;
                &from.as_bytes()[4 * (start + u0 as usize)..4 * (start + u1 as usize)]
            };
            let bytes = (v0..v1).map(row).collect::<Vec<_>>().concat();
            let [u, v] = job.at;
            let to = TexelRect::new(u, v, u + (u1 - u0), v + (v1 - v0));
            self.write(job.to, to, &bytes)?;
        }
        self.passes.log.copies += 1;
        Ok(())
    }

    /// The closed form of step e5, one image after the other: the bytes are
    /// those that `spinext_timing::cards::shadow::Key::coverage` gives.
    fn shadows(&mut self, jobs: &[ShadowJob]) -> Result<(), Error> {
        if jobs.is_empty() {
            return Ok(());
        }
        for job in jobs {
            let SurfaceSize { width, height } = self.size_of(job.image)?;
            let outline = Outline {
                at: job.corner,
                size: job.size,
                radius: job.radius,
            };
            let texel = f64::from(1u32 << job.level);
            let texels = [width, height].map(|v| v as usize);
            let bytes = blurred(&outline, job.sigma, texel, texels);
            let whole = TexelRect::new(0, 0, width, height);
            self.r.write_image(job.image, whole, &bytes)?;
        }
        self.passes.log.shadow_passes += 1;
        Ok(())
    }

    fn release_scratch(&mut self) {
        self.passes.log.scratch_bytes = 0;
    }

    fn release_image(&mut self, image: ImageId) -> Result<(), Error> {
        self.passes.texels.remove(&image);
        self.r.release_image(image)
    }

    fn log(&self) -> PassLog {
        self.passes.log
    }
}
