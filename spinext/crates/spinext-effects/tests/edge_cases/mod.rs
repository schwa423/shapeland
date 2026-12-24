// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Cases at the ends of what the passes may be asked (design/022, step e6),
//! for any renderer: `edges.rs` runs them on `cpu`, `gpu_edges.rs` on
//! `metal`.
//!
//! The content is boxes on whole pixels that do not overlap, so what it
//! gives rendered at full size is known, and so is the f64 sum over all its
//! pixels, in closed form, however large sigma is. Two references come of
//! that, neither of which runs any code of the crate:
//!
//! - [`Boxes::gaussian`]: the Gaussian of the picture that nothing cuts, at
//!   pixels. What is seen of a blur is held to it (4 levels of 255).
//! - [`Boxes::texels`]: what design/022 says a texel of the output is: the
//!   means of 2^m by 2^m pixels, weighed by a Gaussian cut at the reach
//!   whose weights sum to 1 (D-114). What the passes give is held to it (1
//!   level: a half from the rounding to a byte, the rest from 16-bit
//!   floats).

// Each test file uses a part of this.
#![allow(dead_code)]

use std::collections::BTreeSet;

use shapeland_damage::PixelRect;
use shapeland_effects::{
    Conditions, Decisions, Draw, Entry, Kernel, Limits, NodeId, Reason, SessionId,
    TexelRect as Texels, Verdict, decide, reach, working_level,
};
use spinext_core::{
    Color, Frame, ImageId, ImageKind, RasterId, Rect, SurfaceSize, Target, TexelRect, TileSize,
};
use spinext_effects::{BlurJob, BlurNode, Blurs, Content, CopyJob, HeldImage, MOST_REACH, Passes};
use spinext_testkit::rng::Rng;

use crate::common::desk::{ALL, Blur, Desk, marks};
use crate::common::reference::Picture;
use crate::common::{Make, Rig, join, slab};

/// Boxes of whole pixels, no two of which overlap, and their colours.
pub struct Boxes(Vec<(Rect, Color)>);

impl Boxes {
    /// `area` cut by `lines` random lines each way, a colour in most of the
    /// cells and nothing in the others.
    pub fn random(rng: &mut Rng, area: Rect, lines: usize) -> Self {
        let mut cuts = |from: i32, to: i32| {
            let mut cuts = vec![from, to];
            cuts.extend((0..lines).map(|_| rng.range(from.into(), to.into()) as i32));
            cuts.sort_unstable();
            cuts.dedup();
            cuts
        };
        let (xs, ys) = (cuts(area.x0, area.x1), cuts(area.y0, area.y1));
        let mut boxes = Vec::new();
        for y in ys.windows(2) {
            for x in xs.windows(2) {
                if rng.below(5) > 0 {
                    let color = Color::from_bytes(premultiplied(rng));
                    boxes.push((Rect::new(x[0], y[0], x[1], y[1]), color));
                }
            }
        }
        Self(boxes)
    }

    pub fn bounds(&self) -> Rect {
        let rects = self.0.iter().map(|(r, _)| *r);
        rects.fold(Rect::new(0, 0, 0, 0), join)
    }

    fn picture(&self) -> Picture {
        let fill = |(r, _): &(Rect, Color)| {
            slab([0.0, 0.0, f64::from(r.x1 - r.x0), f64::from(r.y1 - r.y0)])
        };
        let boxes = self.0.iter().enumerate();
        Picture {
            fills: self.0.iter().map(fill).collect(),
            items: boxes.map(|(i, (r, c))| (i, [r.x0, r.y0], *c)).collect(),
        }
    }

    /// The sum over the boxes of colour times what `across` gives for its
    /// ends on x and a column, and `down` for those on y and a row: row by
    /// row, four channels each.
    fn sum(
        &self,
        columns: &[i32],
        rows: &[i32],
        across: impl Fn(i32, [i32; 2]) -> f64,
        down: impl Fn(i32, [i32; 2]) -> f64,
    ) -> Vec<[f64; 4]> {
        let mut out = vec![[0.0; 4]; columns.len() * rows.len()];
        for (r, color) in &self.0 {
            let color = color.to_bytes().map(f64::from);
            let x: Vec<f64> = columns.iter().map(|v| across(*v, [r.x0, r.x1])).collect();
            for (row, v) in out.chunks_exact_mut(columns.len()).zip(rows) {
                let y = down(*v, [r.y0, r.y1]);
                for (sum, x) in row.iter_mut().zip(&x) {
                    for c in 0..4 {
                        sum[c] += color[c] * x * y;
                    }
                }
            }
        }
        out
    }

    /// The Gaussian of all the boxes at the pixels of `columns` and `rows`.
    pub fn gaussian(&self, sigma: [f64; 2], columns: &[i32], rows: &[i32]) -> Vec<[f64; 4]> {
        let [x, y] = sigma.map(UpTo::new);
        self.sum(
            columns,
            rows,
            |v, ends| x.between(v, ends),
            |v, ends| y.between(v, ends),
        )
    }

    /// The texels `region` of the output of a blur by `kernel` whose input
    /// holds the texels `input` of the boxes and nothing else.
    fn texels(&self, kernel: Kernel, input: PixelRect, region: PixelRect) -> Vec<[f64; 4]> {
        let side = 1i32 << kernel.level;
        let weights = [0, 1].map(|axis| {
            let sigma = kernel.sigma[axis] / f64::from(side);
            let added = if kernel.level == 0 { 0.0 } else { 0.25 };
            let variance = sigma * sigma - added;
            let far = kernel.reach_texels()[axis] as i32;
            let weight = |k: i32| (-0.5 * f64::from(k).powi(2) / variance).exp();
            let weights: Vec<f64> = (-far..=far).map(weight).collect();
            let sum: f64 = weights.iter().sum();
            weights.into_iter().map(|w| w / sum).collect::<Vec<f64>>()
        });
        let axis = |axis: usize, held: [i32; 2]| {
            let weights = &weights[axis];
            move |texel: i32, [from, to]: [i32; 2]| -> f64 {
                let first = texel - weights.len() as i32 / 2;
                let read = (first..).zip(weights);
                let read = read.filter(|(t, _)| held[0] <= *t && *t < held[1]);
                let part = |t: i32| (to.min((t + 1) * side) - from.max(t * side)).max(0);
                read.map(|(t, w)| w * f64::from(part(t)) / f64::from(side))
                    .sum()
            }
        };
        let columns: Vec<i32> = (region.x0..region.x1).collect();
        let rows: Vec<i32> = (region.y0..region.y1).collect();
        self.sum(
            &columns,
            &rows,
            axis(0, [input.x0, input.x1]),
            axis(1, [input.y0, input.y1]),
        )
    }
}

/// A colour that is within its alpha.
fn premultiplied(rng: &mut Rng) -> [u8; 4] {
    let a = [255, 255, 180, 90][rng.below(4)];
    let mut channel = || rng.range(0, a) as u8;
    [channel(), channel(), channel(), a as u8]
}

/// The weights of a Gaussian over whole pixels, summed up.
struct UpTo {
    tail: i32,
    /// Of the pixels from -tail to -tail + i, i excluded.
    sums: Vec<f64>,
}

impl UpTo {
    fn new(sigma: f64) -> Self {
        let tail = (9.0 * sigma).ceil() as i32;
        let mut sums = vec![0.0];
        for i in -tail..=tail {
            let weight = (-0.5 * (f64::from(i) / sigma).powi(2)).exp();
            sums.push(sums[sums.len() - 1] + weight);
        }
        Self { tail, sums }
    }

    /// The weight of the pixels `from` to `to`, about the centre of `at`.
    fn between(&self, at: i32, [from, to]: [i32; 2]) -> f64 {
        let last = self.sums.len() as i32 - 1;
        let sum = |v: i32| self.sums[(v - at + self.tail).clamp(0, last) as usize];
        (sum(to) - sum(from)) / self.sums[last as usize]
    }
}

/// The kernel `Blurs` uses for `sigma`.
fn kernel(sigma: [f64; 2]) -> Kernel {
    Kernel {
        sigma,
        level: working_level(sigma[0].min(sigma[1])),
    }
}

/// What the passes give for the texels `region` of an output image of just
/// these, from an input image of just the texels `input`.
fn computed(
    rig: &mut Rig,
    boxes: &Boxes,
    kernel: Kernel,
    input: PixelRect,
    region: PixelRect,
) -> Vec<[u8; 4]> {
    let side = 1i32 << kernel.level;
    let size = |r: PixelRect| [r.width() as u32, r.height() as u32];
    let input_at = [input.x0, input.y0];
    let image = boxes.picture().fragment(
        rig,
        input_at.map(|v| v * side),
        size(input).map(|v| v * side as u32),
    );
    let output = rig.image(size(region), ImageKind::Color);
    let job = BlurJob {
        input: image,
        input_at,
        output,
        output_at: [region.x0, region.y0],
        kernel,
        texels: vec![Texels(region)],
    };
    rig.with(|on| on.blur(&job)).unwrap();
    let got = rig.texels(output, size(region));
    rig.release_image(image);
    rig.release_image(output);
    got
}

/// [`computed`] against [`Boxes::texels`]: at most one level apart.
fn holds_to_the_definition(
    rig: &mut Rig,
    boxes: &Boxes,
    kernel: Kernel,
    input: PixelRect,
    region: PixelRect,
) -> f64 {
    let want = boxes.texels(kernel, input, region);
    let got = computed(rig, boxes, kernel, input, region);
    assert_eq!(got.len(), want.len());
    let mut brightest = 0.0f64;
    for (i, (got, want)) in got.iter().zip(&want).enumerate() {
        for c in 0..4 {
            let off = (f64::from(got[c]) - want[c]).abs();
            assert!(
                off <= 1.0,
                "sigma {:?}, m {}, input {input:?}, output {region:?}: channel {c} of texel {i} \
                 is {}, not {:.2}",
                kernel.sigma,
                kernel.level,
                got[c],
                want[c],
            );
            brightest = brightest.max(want[c]);
        }
    }
    brightest
}

/// Input and output images of 1 by 1 texel, 1 by n, n by 1 and of odd
/// sizes, all but one with corners at negative places, in every pairing and
/// at m = 0, 1, 2 and 5: the texels are what the definition says of the
/// input's texels with nothing around them.
///
/// Catches: a row of a small or odd image that a dispatch over tiles of 8
/// leaves out; negative texels halved towards 0; a read before the first
/// or after the last texel that finds a neighbour in the pool; x and y
/// exchanged.
pub fn small_and_odd_images(make: Make) {
    let mut rig = make();
    let mut rng = Rng::new(0x0dd);
    let inputs = [
        [0, 0, 1, 1],
        [-1, -1, 0, 0],
        [-3, -8, -2, 11],
        [-9, -2, 8, -1],
        [-9, -5, 8, 4],
    ];
    let outputs = [
        [0, 0, 1, 1],
        [-1, -1, 0, 0],
        [-2, -6, -1, 9],
        [-7, 1, 10, 2],
        [-5, -3, 6, 10],
    ];
    let rect = |[x0, y0, x1, y1]: [i32; 4]| PixelRect::new(x0, y0, x1, y1);
    for sigma in [[1.0, 2.0], [5.0, 7.0], [12.0; 2], [85.0; 2]] {
        let kernel = kernel(sigma);
        let side = 1 << kernel.level;
        let mut brightest = 0.0f64;
        for input in inputs {
            let [x0, y0, x1, y1] = input.map(|v| v * side);
            // Lines on odd pixels too, and content beyond the input, which
            // the input's image cuts off.
            let area = Rect::new(x0 - 2, y0 - 3, x1 + 3, y1 + 1);
            let boxes = Boxes::random(&mut rng, area, 5);
            for output in outputs {
                let (input, output) = (rect(input), rect(output));
                let shows = holds_to_the_definition(&mut rig, &boxes, kernel, input, output);
                brightest = brightest.max(shows);
            }
        }
        // One texel alone gives little: its weight is 0.02 at m = 1 and up.
        assert!(brightest > 20.0, "sigma {sigma:?}: at most {brightest}");
    }
}

/// A reach of 255 texels and of 256, the most there may be, along x and
/// along y, at m = 0 and m = 1, to the definition; and the blur that would
/// need 257 falls back, while 256 is drawn.
///
/// The last weights are too small for a byte to show one that is missing.
///
/// Catches: a weight's place kept in a byte, or its table one short, so
/// that weights wrap or are read beyond the table; a limit off by one.
pub fn reaches_at_the_limit(make: Make) {
    let mut rig = make();
    let mut rng = Rng::new(0x100);
    let cases = [
        ([1.0, 85.0], [3, 255]),
        ([1.0, 85.3], [3, 256]),
        ([85.0, 1.0], [255, 3]),
        ([85.3, 1.0], [256, 3]),
        ([5.0, 170.0], [8, 255]),
        ([170.6, 5.0], [256, 8]),
    ];
    assert_eq!(MOST_REACH, 256);
    for (sigma, reach) in cases {
        let kernel = kernel(sigma);
        assert_eq!(kernel.reach_texels(), reach, "the case is what it says");
        let region = PixelRect::new(-3, -4, 4, 5);
        let Texels(input) = Texels(region).grown(reach);
        let side = 1 << kernel.level;
        let [x0, y0, x1, y1] = [input.x0, input.y0, input.x1, input.y1].map(|v| v * side);
        let boxes = Boxes::random(&mut rng, Rect::new(x0, y0, x1, y1), 9);
        let shows = holds_to_the_definition(&mut rig, &boxes, kernel, input, region);
        assert!(shows > 40.0, "{sigma:?}: at most {shows}");
    }
    let mut desk = Desk::new(make(), SurfaceSize::new(120, 90));
    for (sigma, verdict) in [
        ([1.0, 85.3], Verdict::Drawn),
        ([85.3, 1.0], Verdict::Drawn),
        ([1.0, 85.4], Verdict::FallsBack(Reason::Transform)),
        ([85.4, 1.0], Verdict::FallsBack(Reason::Transform)),
    ] {
        let mut blur = marks(Blur::new(1, [10, 15], 1.0));
        blur.sigma = sigma;
        assert_eq!(desk.verdicts(&[blur]), [(NodeId(1), verdict)], "{sigma:?}");
    }
    desk.close();
}

/// `boxes` in one blur on a black surface, frame after frame.
struct Stage {
    blurs: Blurs,
    size: SurfaceSize,
    content: Vec<Content>,
    bounds: Rect,
    rasters: BTreeSet<RasterId>,
}

impl Stage {
    fn new(rig: &mut Rig, boxes: &Boxes, size: SurfaceSize) -> Self {
        let instances = rig.with(|on| boxes.picture().instances(on.renderer(), [0, 0]));
        Self {
            blurs: Blurs::new(size, Limits::DEFAULT),
            size,
            rasters: instances.iter().map(|i| i.raster).collect(),
            content: instances.into_iter().map(Content::Instance).collect(),
            bounds: boxes.bounds(),
        }
    }

    /// The surface's pixels with the blur's origin at `origin`, cut by
    /// `clip`; the frame is drawn whole.
    fn draw(&mut self, rig: &mut Rig, sigma: [f64; 2], origin: [i32; 2], clip: Rect) -> Vec<u8> {
        let node = BlurNode {
            node: NodeId(1),
            sigma,
            scale: 1.0,
            origin,
            fraction: [0.0; 2],
            opacity: 255,
            clip,
            visible: true,
            bounds: self.bounds,
            content: self.content.clone(),
            damage: Vec::new(),
        };
        let decisions = Decisions {
            nodes: vec![(node.node, Verdict::Drawn)],
            ..Decisions::default()
        };
        let blurs = &mut self.blurs;
        let shown = rig
            .with(|on| blurs.frame(on, &[node], &decisions, 0))
            .unwrap();
        assert_eq!(shown.drawn, [(NodeId(1), Draw::Effect)]);
        let mut frame = Frame::new(self.size, Color::new(0, 0, 0, 255));
        shown.push(0, &mut frame);
        let mut target = Target::new(self.size);
        rig.render(&frame, TileSize::T16, &mut target);
        target.into_bytes()
    }

    fn close(self, rig: &mut Rig) {
        let blurs = self.blurs;
        rig.with(|on| blurs.close(on)).unwrap();
        self.rasters.into_iter().for_each(|id| rig.release(id));
    }
}

/// The largest difference, in levels, between what is seen on a black
/// surface of `size` with the blur's origin at `origin` and the Gaussian of
/// all of `boxes`, over every `step`-th column and row.
fn off(
    boxes: &Boxes,
    sigma: [f64; 2],
    got: &[u8],
    size: SurfaceSize,
    origin: [i32; 2],
    step: usize,
) -> (f64, [i32; 2]) {
    let columns: Vec<i32> = (0..size.width as i32).step_by(step).collect();
    let rows: Vec<i32> = (0..size.height as i32).step_by(step).collect();
    let on_grid = |v: &[i32], i: usize| v.iter().map(|v| v - origin[i]).collect::<Vec<_>>();
    let want = boxes.gaussian(sigma, &on_grid(&columns, 0), &on_grid(&rows, 1));
    let mut most = (0.0, [0, 0]);
    for (j, y) in rows.iter().enumerate() {
        for (i, x) in columns.iter().enumerate() {
            let at = 4 * (*y as usize * size.width as usize + *x as usize);
            let want = want[j * columns.len() + i];
            for c in 0..3 {
                let off = (f64::from(got[at + c]) - want[c]).abs();
                if off > most.0 {
                    most = (off, [*x, *y]);
                }
            }
        }
    }
    most
}

/// What is seen where m is 6, 7 and 8 (sigma 170 to 640), and at the longest
/// reach there may be, on a small surface in the middle of large content:
/// within 4 levels of the f64 Gaussian, like the smaller sigmas in
/// `against_the_gaussian`.
///
/// Choice: 8 is the most a paint can enlarge by. An input at m = 8 is about
/// 5,100 pixels a side, 105 MB, so it is drawn at one place only, where the
/// others are at two and copy what they keep.
///
/// Catches: a halving too few or too many; places on the grid that leave 16
/// bits at a level's shift; an enlargement that stops at 32.
pub fn seen_at_the_largest(make: Make, sigmas: &[([f64; 2], u32)]) {
    let mut rig = make();
    let mut rng = Rng::new(0x640);
    let size = SurfaceSize::new(90, 70);
    for (sigma, level) in sigmas {
        assert_eq!(kernel(*sigma).level, *level, "the case is what it says");
        let far = sigma.map(|s| (3.0 * s) as i32);
        let area = Rect::new(-far[0] - 7, -far[1] - 5, far[0] + 50, far[1] + 90);
        let boxes = Boxes::random(&mut rng, area, 5);
        let mut stage = Stage::new(&mut rig, &boxes, size);
        // A corner of the grid's texels is on the surface.
        let origins = [[41, 33], [40 - (1 << level), 20 + (1 << level)]];
        let places = if *level == 8 { 1 } else { 2 };
        for origin in origins.into_iter().take(places) {
            let got = stage.draw(&mut rig, *sigma, origin, ALL);
            let (most, at) = off(&boxes, *sigma, &got, size, origin, 3);
            eprintln!("sigma {sigma:?}, origin {origin:?}: {most:.2} of 255 at {at:?}");
            assert!(most <= 4.0, "sigma {sigma:?}: {most:.2} of 255 at {at:?}");
            assert!(got.iter().any(|v| (20..250).contains(v)), "nothing seen");
        }
        stage.close(&mut rig);
    }
}

/// A blur cut at each edge and at each corner of the surface, and on all
/// sides, its content going on beyond: byte for byte the part of the same
/// blur on a surface that cuts nothing, and that one is within 4 levels of
/// the f64 Gaussian of the uncut picture at every pixel. So each cut
/// picture is held to the Gaussian, which P8, of the same code twice,
/// cannot do. The cuts are met thrice: by blurs that held nothing, by one
/// that keeps its levels from cut to cut, and by a clip in place of the
/// surface.
///
/// Catches: content beyond the surface or the clip left out of the input;
/// an input or an output region short of the reach or of the filter's texel
/// on one side, whether or not levels are kept; a strip made for one edge
/// and not for the other; a clip taken for the content's.
pub fn cut_at_every_edge(make: Make) {
    let mut rig = make();
    let mut rng = Rng::new(0xed6e);
    let area = Rect::new(-7, -5, 240, 170);
    let boxes = Boxes::random(&mut rng, area, 7);
    let bounds = boxes.bounds();
    let window = [111, 83];
    for sigma in [[3.0; 2], [11.0; 2], [4.0, 26.0], [45.0; 2]] {
        let by = sigma.map(|s| reach(s) as i32 + 9);
        let origin = [by[0] - bounds.x0, by[1] - bounds.y0];
        let whole = SurfaceSize::new(
            (bounds.x1 - bounds.x0 + 2 * by[0]) as u32,
            (bounds.y1 - bounds.y0 + 2 * by[1]) as u32,
        );
        let mut on_whole = Stage::new(&mut rig, &boxes, whole);
        let uncut = on_whole.draw(&mut rig, sigma, origin, ALL);
        let (most, at) = off(&boxes, sigma, &uncut, whole, origin, 1);
        eprintln!("sigma {sigma:?}, uncut: {most:.2} of 255 at {at:?}");
        assert!(most <= 4.0, "sigma {sigma:?}: {most:.2} of 255 at {at:?}");

        let small = SurfaceSize::new(window[0] as u32, window[1] as u32);
        let mut kept = Stage::new(&mut rig, &boxes, small);
        // The windows lie a third beyond the whole surface or in its middle.
        let places = |all: u32, part: i32| {
            let all = all as i32;
            [-part / 3, (all - part) / 2, all - part + part / 3]
        };
        for y in places(whole.height, window[1]) {
            for x in places(whole.width, window[0]) {
                let what = format!("sigma {sigma:?}, window at ({x}, {y})");
                let at = [origin[0] - x, origin[1] - y];
                // Beyond the whole surface nothing is seen of the blur.
                let mut want = vec![0; 4 * (window[0] * window[1]) as usize];
                want.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
                let shared = Rect::new(
                    x.max(0),
                    y.max(0),
                    (x + window[0]).min(whole.width as i32),
                    (y + window[1]).min(whole.height as i32),
                );
                let row = 4 * (shared.x1 - shared.x0) as usize;
                for v in shared.y0..shared.y1 {
                    let from = 4 * (v as usize * whole.width as usize + shared.x0 as usize);
                    let to = 4 * ((v - y) * window[0] + shared.x0 - x) as usize;
                    want[to..to + row].copy_from_slice(&uncut[from..from + row]);
                }

                let mut fresh = Stage::new(&mut rig, &boxes, small);
                let got = fresh.draw(&mut rig, sigma, at, ALL);
                fresh.close(&mut rig);
                assert!(got == want, "{what}, nothing kept");
                let got = kept.draw(&mut rig, sigma, at, ALL);
                assert!(got == want, "{what}, levels kept");

                let got = on_whole.draw(&mut rig, sigma, origin, shared);
                for v in 0..whole.height as i32 {
                    for u in 0..whole.width as i32 {
                        let i = 4 * (v * whole.width as i32 + u) as usize;
                        let inside = shared.contains(u, v);
                        let want: &[u8] = if inside {
                            &uncut[i..i + 4]
                        } else {
                            &[0, 0, 0, 255]
                        };
                        assert!(&got[i..i + 4] == want, "{what}, by a clip: ({u}, {v})");
                    }
                }
            }
        }
        kept.close(&mut rig);
        on_whole.close(&mut rig);
    }
}

/// `n` texels, any that a colour image may hold.
pub fn noise(rng: &mut Rng, n: usize) -> Vec<[u8; 4]> {
    (0..n).map(|_| premultiplied(rng)).collect()
}

/// A new colour image of `size` with these texels, written by the CPU.
pub fn image_of(rig: &mut Rig, size: [u32; 2], texels: &[[u8; 4]]) -> ImageId {
    let image = rig.image(size, ImageKind::Color);
    let all = TexelRect::new(0, 0, size[0], size[1]);
    rig.with(|on| on.renderer().write_image(image, all, texels.as_flattened()))
        .unwrap();
    image
}

/// An image of the texels of a region.
struct Kept {
    image: ImageId,
    over: PixelRect,
    texels: Vec<[u8; 4]>,
}

impl Kept {
    /// Every texel of `over` at random.
    fn new(rig: &mut Rig, rng: &mut Rng, over: PixelRect) -> Self {
        let texels = noise(rng, over.area() as usize);
        let size = [over.width() as u32, over.height() as u32];
        Self {
            image: image_of(rig, size, &texels),
            over,
            texels,
        }
    }

    fn index(&self, x: i32, y: i32) -> usize {
        (y - self.over.y0) as usize * self.over.width() as usize + (x - self.over.x0) as usize
    }

    fn check(&self, rig: &mut Rig, what: &str) {
        let size = [self.over.width() as u32, self.over.height() as u32];
        let got = rig.texels(self.image, size);
        if let Some(i) = (0..got.len()).find(|&i| got[i] != self.texels[i]) {
            let at = [i as u32 % size[0], i as u32 / size[0]];
            panic!(
                "{what}: texel {at:?} is {:?}, not {:?}",
                got[i], self.texels[i]
            );
        }
    }
}

/// Copies alone, of two regions at once, each of which grows, moves, shrinks
/// to a line and to a texel, grows again and goes elsewhere: what is in the
/// old region and in the new one is copied to a new image in random pieces,
/// all in one pass. The new image is then what a plain copy makes it: the
/// pieces, and what it held before everywhere else; and the old one is as
/// it was.
///
/// Only for passes that read what the CPU wrote to an image, which those of
/// the GPU do.
///
/// Catches: the row of one image taken for the other's; a source place added
/// where it is to be taken off; a piece at an odd place or of one texel left
/// out; a value or its alpha changed on the way through a float; the first
/// job's images used for all.
pub fn copies_of_a_moving_region(make: Make) {
    let mut rig = make();
    let mut rng = Rng::new(0xc0b1);
    let regions = [
        [-5, -3, 8, 6],
        [-20, -9, 31, 21],
        [-4, -9, 47, 21],
        [-4, 3, 47, 33],
        [10, 10, 11, 27],
        [10, 20, 11, 21],
        [-40, -41, 61, 37],
        [-17, -41, 60, -40],
        [-90, -90, -10, -39],
    ]
    .map(|[x0, y0, x1, y1]| PixelRect::new(x0, y0, x1, y1));
    let n = regions.len();
    // The second is three steps ahead.
    let mut kept = [0, 3].map(|first| Kept::new(&mut rig, &mut rng, regions[first]));
    for step in 1..n {
        let mut jobs = Vec::new();
        let mut next = Vec::new();
        for (old, ahead) in kept.iter().zip([0, 3]) {
            let mut new = Kept::new(&mut rig, &mut rng, regions[(step + ahead) % n]);
            let both = old.over.intersection(new.over);
            let mut cuts = |from: i32, to: i32| {
                let mut cuts = vec![from, to];
                cuts.extend((0..2).map(|_| rng.range(from.into(), to.into()) as i32));
                cuts.sort_unstable();
                cuts
            };
            let (xs, ys) = if both.is_empty() {
                (Vec::new(), Vec::new())
            } else {
                (cuts(both.x0, both.x1), cuts(both.y0, both.y1))
            };
            for y in ys.windows(2) {
                for x in xs.windows(2) {
                    // Some pieces are not copied.
                    if x[0] == x[1] || y[0] == y[1] || rng.below(6) == 0 {
                        continue;
                    }
                    let [u0, u1] = [x[0], x[1]].map(|v| (v - old.over.x0) as u32);
                    let [v0, v1] = [y[0], y[1]].map(|v| (v - old.over.y0) as u32);
                    jobs.push(CopyJob {
                        from: old.image,
                        source: TexelRect::new(u0, v0, u1, v1),
                        to: new.image,
                        at: [(x[0] - new.over.x0) as u32, (y[0] - new.over.y0) as u32],
                    });
                    for y in y[0]..y[1] {
                        for x in x[0]..x[1] {
                            let to = new.index(x, y);
                            new.texels[to] = old.texels[old.index(x, y)];
                        }
                    }
                }
            }
            next.push(new);
        }
        rng.shuffle(&mut jobs);
        let start = rig.log();
        rig.with(|on| on.copy(&jobs)).unwrap();
        let log = rig.log().since(&start);
        let some = u64::from(!jobs.is_empty());
        assert_eq!((log.copies, log.dispatches, log.passes()), (some, some, 0));
        for (which, (old, new)) in kept.iter().zip(&next).enumerate() {
            new.check(
                &mut rig,
                &format!("region {which}, step {step}, the new image"),
            );
            old.check(
                &mut rig,
                &format!("region {which}, step {step}, the old image"),
            );
        }
        kept.iter().for_each(|old| rig.release_image(old.image));
        kept = next.try_into().ok().expect("two regions");
    }
}

/// The scratch while one sigma grows slowly, by half a pixel a frame from 2
/// to 50, and falls again: the bytes held change in at most a quarter of the
/// frames. The other sigma keeps m at 0, so the reach is counted in pixels
/// and what is needed is another number in every frame.
///
/// Choice: a quarter, since the ruling names no step. Doubling changes them
/// about three times on the way up.
///
/// A buffer replaced by one as large cannot be seen here.
///
/// Catches: scratch of just the size asked, on the way up or down.
pub fn scratch_grows_in_steps(make: Make) {
    let mut desk = Desk::new(make(), SurfaceSize::new(120, 90));
    let mut blur = marks(Blur::new(1, [10, 15], 1.0));
    let mut changes = Vec::new();
    let mut last = None;
    let up = (0..=96).map(|i| 2.0 + 0.5 * f64::from(i));
    let sigmas: Vec<f64> = up.clone().chain(up.rev().skip(1)).collect();
    for sigma in &sigmas {
        blur.sigma = [1.0, *sigma];
        let (_, log) = desk.take(&[blur.clone()]).unwrap();
        assert_eq!(log.blurs, 2, "sigma {sigma}: it is blurred anew");
        if last.is_some_and(|last| last != log.scratch_bytes) {
            changes.push((*sigma, log.scratch_bytes));
        }
        last = Some(log.scratch_bytes);
    }
    assert!(last > Some(0), "scratch is counted");
    assert!(
        4 * changes.len() <= sigmas.len(),
        "{} changes in {} frames: {changes:?}",
        changes.len(),
        sigmas.len()
    );
    desk.close();
}

/// What a frame of [`the_allowance_holds`] met.
#[derive(Clone, Copy, Debug, Default)]
pub struct Met {
    /// Frames that showed a hidden blur again and made nothing.
    pub kept: u32,
    /// Frames after which less was held than before.
    pub let_go: u32,
    /// Frames in which a blur fell back for lack of room.
    pub fell_back: u32,
}

/// The images as allocated and the scratch, after each frame of a sequence
/// in which one blur's sigma rises and falls and two blurs hide and return,
/// alone and together. The allowance is `percent` of the most that either
/// blur is charged in the sequence. By the rulings after the code review:
///
/// - all that is held is within the allowance, but for what `decide` charged
///   the drawn blurs and what their images are rounded out by;
/// - with nothing drawn it is within the allowance, whatever was drawn
///   before;
/// - scratch goes before levels do: no level is let go of while scratch that
///   nothing needs is held.
///
/// Choice: a drawn blur's images may be rounded out by 15 texels on each
/// side, and nothing is granted for a step of the scratch, since a step is
/// counted as held and is no rounding of an image. The blurs are all there
/// is on this display, so what `Blurs::frame` is told to stay within is the
/// allowance. `on` is not the watched kind of `common`, which does not pass
/// on the release of scratch.
///
/// The shadows' part is not here: they share an allowance with a blur only
/// in `Player`, whose public interface neither hides the panel nor takes
/// limits.
///
/// Catches: scratch of the largest blur so far held beside hidden levels,
/// or while a small one is drawn, over the allowance; regions counted
/// without their rounding; levels let go of for scratch's sake.
pub fn the_allowance_holds(on: &mut dyn Passes, percent: u64) -> Met {
    let mut rng = Rng::new(0xa110);
    let surface = SurfaceSize::new(160, 120);
    let mut node = |id: u64, origin: [i32; 2], size: [i32; 2], sigma: f64| {
        let boxes = Boxes::random(&mut rng, Rect::new(0, 0, size[0], size[1]), 2);
        let content = boxes.picture().instances(on.renderer(), [0, 0]);
        BlurNode {
            node: NodeId(id),
            sigma: [sigma; 2],
            scale: 1.0,
            origin,
            fraction: [0.0; 2],
            opacity: 255,
            clip: ALL,
            visible: true,
            bounds: Rect::new(0, 0, size[0], size[1]),
            content: content.into_iter().map(Content::Instance).collect(),
            damage: Vec::new(),
        }
    };
    let nodes = [
        node(1, [30, 25], [60, 40], 1.0),
        node(2, [70, 60], [50, 45], 7.0),
    ];
    let mut frames = Vec::new();
    for sigma in [3.0, 4.5, 6.0, 9.5, 14.0, 19.5, 30.0, 19.5, 9.5, 6.0, 3.0] {
        // The rise and fall is seen, and between two of its values the
        // blurs are hidden and shown in every way.
        for shown in [
            [true, false],
            [false, false],
            [true, false],
            [false, true],
            [false, false],
            [true, true],
        ] {
            let mut frame = nodes.clone();
            frame[0].sigma = [sigma; 2];
            (frame[0].visible, frame[1].visible) = (shown[0], shown[1]);
            frames.push(frame);
        }
    }

    let mut blurs = Blurs::new(surface, Limits::DEFAULT);
    let charge = |blurs: &Blurs, node: &BlurNode| match &blurs.entries(node)[..] {
        [] => 0,
        [Entry::Effect(effect)] => effect.charge.bytes(),
        entries => panic!("one blur is one entry, not {entries:?}"),
    };
    let most = frames.iter().flatten().map(|n| charge(&blurs, n)).max();
    // A display one pixel high is an allowance of any number of pixels.
    let display = [(most.unwrap() * percent).div_ceil(400) as u32, 1];
    let allowance = 4 * u64::from(display[0]);
    let limits = Limits {
        display_areas: 1,
        ..Limits::DEFAULT
    };
    let conditions = Conditions {
        image_item: true,
        omits_effects: false,
    };
    let mut met = Met::default();
    let mut before = [0, 0];
    for (f, frame) in frames.iter().enumerate() {
        let entries: Vec<Entry> = frame.iter().flat_map(|n| blurs.entries(n)).collect();
        let decisions = decide(SessionId(0), &entries, display, conditions, &limits);
        let start = on.log();
        let shown = blurs.frame(on, frame, &decisions, allowance).unwrap();
        let log = on.log().since(&start);

        let is_drawn = |n: &&BlurNode| shown.drawn.contains(&(n.node, Draw::Effect));
        let drawn: Vec<&BlurNode> = frame.iter().filter(is_drawn).collect();
        let charged: u64 = drawn.iter().map(|n| charge(&blurs, n)).sum();
        let images = drawn.iter().flat_map(|n| {
            let held = blurs.held(n.node);
            let (input, output) = (held.input, held.output);
            [input.expect("level two"), output.expect("level one")]
        });
        let rounding = |i: HeldImage| {
            let [w, h] = i.size.map(u64::from);
            i.bytes() - 4 * w.saturating_sub(30) * h.saturating_sub(30)
        };
        let rounding: u64 = images.map(rounding).sum();

        let what = format!("{percent}%, frame {f}, sigma {}", frame[0].sigma[0]);
        let [levels, scratch] = [blurs.bytes(), log.scratch_bytes];
        let most = allowance.max(charged + rounding);
        assert!(
            levels + scratch <= most,
            "{what}: images of {levels} bytes and scratch of {scratch}, over {most}, \
             the allowance being {allowance} and {} drawn",
            drawn.len()
        );
        if drawn.is_empty() && levels < before[0] {
            assert_eq!(scratch, 0, "{what}: levels went before the scratch");
        }
        met.kept += u32::from(!drawn.is_empty() && log.passes() == 0);
        met.let_go += u32::from(levels + scratch < before[0] + before[1]);
        let visible = frame.iter().filter(|n| n.visible).count();
        met.fell_back += u32::from(drawn.len() < visible);
        before = [levels, scratch];
    }
    blurs.close(on).unwrap();
    met
}

/// What the sequences of all the allowances tried met together.
pub fn is_met(all: &[Met]) {
    let any = |of: fn(&Met) -> u32| all.iter().any(|m| of(m) > 0);
    assert!(any(|m| m.kept), "levels are kept over a hiding: {all:?}");
    assert!(any(|m| m.let_go), "something is let go of: {all:?}");
    assert!(any(|m| m.fell_back), "some allowance is tight: {all:?}");
}
