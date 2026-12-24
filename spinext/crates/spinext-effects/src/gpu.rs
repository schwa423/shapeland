// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The passes on the GPU: compute kernels on the images of a
//! `MetalRenderer`, in command buffers of its queue (`image_pass`), and
//! renders into its images (`render_to_image`). Scratch is this module's
//! own, four 16-bit floats a texel.
//!
//! A pass is one dispatch of a kernel of `effects.metal`, over the tiles of
//! all its rects or images. What it reads besides texels is one [`Table`],
//! a buffer of its own, so nothing is written that a command buffer in
//! flight may still read. The scratch is one buffer that every blur uses
//! again: Metal orders the passes that touch it.

use std::f64::consts::FRAC_1_SQRT_2;
use std::fmt;

use objc2::Message;
use objc2::rc::Retained;
use objc2_metal::{MTLBuffer, MTLCommandBuffer, MTLCommandBufferStatus, MTLCommandEncoder};
use shapeland_damage::PixelRect;
use shapeland_effects::{Decisions, FrameCost, NodeId, NodeWork, Timed};
use spinext_core::{Error, Frame, ImageId, Renderer, TexelRect};
use spinext_metal::images::{ImagePass, ImageRegion, ImageRender};
use spinext_metal::metal::{
    Buffer, CommandBuffer, ComputeEncoder, Device, Pipeline, compile, compute_encoder, dispatch_in,
    is_finished, pipeline, private_buffer, shared_buffer, wait,
};
use spinext_metal::renderer::MetalRenderer;

use crate::costs::{CostError, FrameTimers, Timer};
use crate::coverage::Outline;
use crate::cpu::tiles;
use crate::geometry::{BlurStages, MOST_REACH, SCRATCH_TEXEL, Stage, grown_scratch};
use crate::{BlurJob, CopyJob, FRAGMENT_TILE, PassLog, Passes, ShadowJob};

/// The side of a threadgroup's tile, in cells, as in `effects.metal`.
const TILE: u32 = 8;

/// What the GPU form of the passes holds for one renderer: its pipelines,
/// its scratch and the tables its kernels read.
#[derive(Debug)]
pub struct MetalPasses {
    log: PassLog,
    device: Retained<Device>,
    halve: Retained<Pipeline>,
    blur: Retained<Pipeline>,
    shadow: Retained<Pipeline>,
    /// Of `log.scratch_bytes` bytes, or of one texel: a kernel's argument is
    /// at least that long, also in a pass that reads none of it.
    scratch: Retained<Buffer>,
    /// The command buffers since the last [`Self::take_times`], if they are
    /// timed. A record of its own beside `frames`, because it answers another
    /// question: a benchmark's, for the sum of all the passes, now, for which
    /// it waits, and which it adds to the renders of the renderer's own
    /// probe. `frames` is a running display's: it never waits, it holds the
    /// renders itself, and it knows whose each time is. One record for both
    /// would count the renders twice in the benchmark's sum.
    timed: Option<Vec<(PassKind, Retained<CommandBuffer>)>>,
    /// Of the frames asked for by [`Self::start_frame`].
    frames: FrameTimers<Committed>,
}

/// What a frame asked for committed, kept for its time.
enum Committed {
    /// A command buffer of [`MetalPasses`].
    Pass(Retained<CommandBuffer>),
    /// A fragment, or what is beneath a panel.
    Render(ImageRender),
}

impl fmt::Debug for Committed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Pass(_) => "Pass",
            Self::Render(_) => "Render",
        })
    }
}

impl Timer for Committed {
    fn seconds(&self) -> Result<Option<f64>, String> {
        match self {
            Self::Render(render) => render.gpu_seconds(),
            Self::Pass(commands) if !is_finished(commands) => Ok(None),
            Self::Pass(commands) => {
                if commands.status() == MTLCommandBufferStatus::Error {
                    // It has finished, so this returns at once, with the
                    // driver's text. It counts as a wait, which is why the
                    // good ones do not come here.
                    wait(commands)?;
                }
                Ok(Some(commands.GPUEndTime() - commands.GPUStartTime()))
            }
        }
    }
}

/// What a command buffer of [`MetalPasses`] was for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PassKind {
    /// One [`Passes::blur`]: the halvings and both ways.
    Blur,
    /// One [`Passes::shadows`].
    Shadows,
    /// One [`Passes::copy`].
    Copy,
}

/// The GPU time of one command buffer, for the step's report. A fragment's
/// render is in the renderer's own probe.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PassTime {
    /// What it was for.
    pub kind: PassKind,
    /// `GPUEndTime` less `GPUStartTime`.
    pub gpu_seconds: f64,
}

/// Where the texels of a grid are: `EffectPlane` of `effects.metal`.
#[derive(Clone, Copy, Debug)]
struct Plane {
    is_scratch: bool,
    /// The first texel in its buffer, and texels from a row to the next.
    base: u32,
    stride: u32,
    /// The grid's texel that is the first.
    at: [i32; 2],
    size: [u32; 2],
}

impl Plane {
    /// A colour image whose first texel is `at` on the grid.
    fn image(region: &ImageRegion, at: [i32; 2]) -> Self {
        Self {
            is_scratch: false,
            base: (region.offset / 4) as u32,
            stride: (region.row_bytes / 4) as u32,
            at,
            size: [region.size.width, region.size.height],
        }
    }

    /// The texels of scratch from `base` on, which hold `over`.
    fn scratch(over: PixelRect, base: u32) -> Self {
        let size = [over.width() as u32, over.height() as u32];
        Self {
            is_scratch: true,
            base,
            stride: size[0],
            at: [over.x0, over.y0],
            size,
        }
    }

    fn words(&self) -> [u32; 7] {
        let ([x, y], [w, h]) = (self.at.map(|v| v as u32), self.size);
        [
            u32::from(self.is_scratch),
            self.base,
            self.stride,
            x,
            y,
            w,
            h,
        ]
    }
}

/// What a kernel reads besides texels: the head, its rows, and the weights
/// or the strips after them. All fields are of four bytes, in the order of
/// the structs in `effects.metal`.
#[derive(Debug, Default)]
struct Table {
    rows: u32,
    /// The rows' words.
    words: Vec<u32>,
    /// The threadgroups of the rows so far.
    groups: u32,
    /// Whether a blur is along y.
    down: bool,
    /// How many weights or strips there are, and their words.
    more: u32,
    more_words: Vec<u32>,
}

impl Table {
    /// Starts a row that writes `width` × `height` cells.
    fn row(&mut self, [width, height]: [u32; 2]) {
        let across = width.div_ceil(TILE);
        self.words.extend([self.groups, across, width, height]);
        self.groups += across * height.div_ceil(TILE);
        self.rows += 1;
    }

    /// A row that computes the texels `rect` of `to` from `from`.
    fn texels(&mut self, rect: PixelRect, to: &Plane, from: &Plane) {
        self.row([rect.width() as u32, rect.height() as u32]);
        self.words.extend([rect.x0 as u32, rect.y0 as u32]);
        self.words.extend(to.words());
        self.words.extend(from.words());
    }

    /// Rows for all of `stage`.
    fn stage(&mut self, stage: &Stage, to: &Plane, from: &Plane) {
        for rect in &stage.rects {
            self.texels(*rect, to, from);
        }
    }

    /// A row that evaluates `job` for all of its image, and its strips.
    fn shadow(&mut self, job: &ShadowJob, region: &ImageRegion) {
        let outline = Outline {
            at: job.corner,
            size: job.size,
            radius: job.radius,
        };
        let first_strip = self.more;
        for strip in outline.corner_strips(job.sigma) {
            let [left, right] = strip.ends;
            let strip = [left, right, strip.top, strip.bottom, strip.height];
            self.more_words.extend(strip.map(float));
            self.more += 1;
        }
        let texels = region.size.width;
        self.row([texels.div_ceil(4), region.size.height]);
        self.words.extend([
            (region.offset / 4) as u32,
            (region.row_bytes / 4) as u32,
            texels,
            first_strip,
            self.more - first_strip,
        ]);
        let texel = f64::from(1u32 << job.level);
        let [[left, right], [top, bottom]] = outline.middle();
        let k = FRAC_1_SQRT_2 / job.sigma;
        let lengths = [texel, k, left, right, top, bottom];
        self.words.extend(lengths.map(float));
    }

    /// The weights of a blur.
    fn with_weights(mut self, weights: &[f32]) -> Self {
        self.more = weights.len() as u32;
        self.more_words = weights.iter().map(|w| w.to_bits()).collect();
        self
    }

    /// The bytes, for images in a buffer of `image_words` words.
    fn bytes(&self, image_words: u32, scratch_texels: u32) -> Vec<u8> {
        let head = [
            self.rows,
            self.more,
            u32::from(self.down),
            image_words,
            scratch_texels,
        ];
        let words = head.iter().chain(&self.words).chain(&self.more_words);
        words.flat_map(|w| w.to_ne_bytes()).collect()
    }
}

impl MetalPasses {
    /// Compiles the kernels for `r`'s device. An error is the compiler's.
    pub fn new(r: &mut MetalRenderer) -> Result<Self, String> {
        // A pass that is not committed: the way to the renderer's device.
        let pass = r.image_pass(&[], &[]).map_err(|e| format!("{e:?}"))?;
        let device = pass.command_buffer().device();
        drop(pass);
        let library = compile(&device, include_str!("effects.metal"))?;
        Ok(Self {
            log: PassLog::default(),
            halve: pipeline(&device, &library, "effect_halve")?,
            blur: pipeline(&device, &library, "effect_blur")?,
            shadow: pipeline(&device, &library, "effect_shadow")?,
            scratch: private_buffer(&device, SCRATCH_TEXEL as usize),
            timed: None,
            frames: FrameTimers::default(),
            device,
        })
    }

    /// The passes on `r`, which every call must be given.
    pub fn on<'a>(&'a mut self, r: &'a mut MetalRenderer) -> OnMetal<'a> {
        OnMetal { passes: self, r }
    }

    /// Starts (from none) or ends the recording of [`PassTime`]s.
    pub fn set_timed(&mut self, on: bool) {
        self.timed = on.then(Vec::new);
    }

    /// The times recorded since the last call, in commit order. Waits for
    /// the command buffers still running. If one failed, its error; the
    /// recording is empty afterwards all the same.
    pub fn take_times(&mut self) -> Result<Vec<PassTime>, String> {
        type Timed = (PassKind, Retained<CommandBuffer>);
        let committed = self.timed.as_mut().map(std::mem::take).unwrap_or_default();
        let time = |(kind, commands): Timed| -> Result<PassTime, String> {
            wait(&commands).map_err(|e| format!("an effect's command buffer: {e}"))?;
            Ok(PassTime {
                kind,
                gpu_seconds: commands.GPUEndTime() - commands.GPUStartTime(),
            })
        };
        committed.into_iter().map(time).collect()
    }

    /// Asks for the cost of `frame`, a number of the caller's: whatever is
    /// asked of the passes from here on belongs to it, up to
    /// [`Self::end_frame`] if the frame was made, or to
    /// [`Self::give_up_frame`] if anything of it ended in an error. One of
    /// the two follows every start: until then the command buffers are kept,
    /// also those of later frames that nobody asked for. A start gives up
    /// what an earlier one left.
    ///
    /// Asking adds no pass and no wait. Of a frame not asked for nothing is
    /// recorded or kept.
    ///
    /// There is no guard that would give the frame up when dropped: it would
    /// borrow the passes for the length of the frame, and since a caller asks
    /// for some frames and not for others, it would draw each frame in two
    /// ways, through the guard and without it. With two calls the frame is
    /// drawn in one way, and its one `Result` picks the call that follows.
    pub fn start_frame(&mut self, frame: u64) {
        self.frames.start(frame);
    }

    /// Gives up the frame started, as after an error of
    /// [`crate::Blurs::frame`] or of [`crate::Backdrops::frame`]: its command
    /// buffers are let go of, it is never told of, and nothing is recorded
    /// until the next start. Nothing if no frame was started. Frames that
    /// were ended are not touched.
    pub fn give_up_frame(&mut self) {
        self.frames.give_up();
    }

    /// Ends the frame started, and tells of it: with the `work` it made, as
    /// [`crate::BlurFrame::work`] and [`crate::BackdropFrame::work`] give it
    /// and the caller adds for its shadows, and with its times pending. If it
    /// asked for nothing on the GPU, its times are known: none. `None` if no
    /// frame was started.
    ///
    /// Every frame told as pending is to be taken by [`Self::take_costs`],
    /// also after the last one asked for: until then its command buffers are
    /// kept, without a bound on how many. None is dropped to make one,
    /// because its owner would wait for its times for ever.
    pub fn end_frame(&mut self, work: Vec<NodeWork>) -> Option<FrameCost> {
        self.frames.end(work)
    }

    /// The frames ended whose times have become known since the last call,
    /// oldest first, each once and with its work again. Never waits: a frame
    /// that the GPU has not finished comes with a later call, and those
    /// behind it as well.
    ///
    /// The times are in commit order: one for each second render, each
    /// fragment's render and each node's blur, by node and session. All
    /// shadows of a call of [`Passes::shadows`] share one time, and so do the
    /// copies of a call of [`Passes::copy`]: it is told as it is, for the
    /// kind, and divided among no nodes. What had nothing to do has no time.
    ///
    /// Each is the time of a whole command buffer, and that also holds what
    /// waited for the next one, whoever asked for it: the copy of all images
    /// into a pool that has grown, the uploads into the images it uses and,
    /// for a render, the fills that were queued. So the first pass after a
    /// growth, whatever node it is of, is charged for moving everybody's
    /// images. The GPU gives one time a command buffer, so the parts cannot
    /// be told apart here.
    ///
    /// # Errors
    ///
    /// For the oldest frame that waits, if one of its command buffers failed
    /// or it has a render or a blur of no known node
    /// ([`Passes::start_node`]). The error has the frame's number and, of a
    /// command buffer, the driver's text. That frame is told no more; the
    /// others come with the next calls, those with good times as ever. (The
    /// renderer's own calls still panic at a command buffer that failed.)
    pub fn take_costs(&mut self) -> Result<Vec<FrameCost>, CostError> {
        self.frames.take()
    }

    /// Holds `bytes` of scratch. A buffer that a command buffer still uses
    /// lives as long as that one.
    fn hold_scratch(&mut self, bytes: u64) {
        if bytes != self.log.scratch_bytes {
            let length = bytes.max(SCRATCH_TEXEL) as usize;
            self.scratch = private_buffer(&self.device, length);
            self.log.scratch_bytes = bytes;
        }
    }

    /// One dispatch of `kernel` over the texels of `table`, on images in
    /// `images`.
    fn dispatch(
        &self,
        encoder: &ComputeEncoder,
        kernel: &Pipeline,
        images: &Buffer,
        table: &Table,
    ) {
        let scratch_texels = self.log.scratch_bytes / SCRATCH_TEXEL;
        let table_bytes = table.bytes(words_of(images), scratch_texels as u32);
        let table_buffer = shared_buffer(&self.device, &table_bytes);
        let buffers = [images, &self.scratch, &table_buffer];
        dispatch_in(encoder, kernel, &buffers, table.groups as usize, THREADS);
    }

    fn commit(&mut self, pass: ImagePass<'_>, kind: PassKind) {
        if let Some(timed) = &mut self.timed {
            timed.push((kind, pass.command_buffer().retain()));
        }
        if let Some(frame) = self.frames.open() {
            let of = match kind {
                PassKind::Blur => frame.blur(),
                PassKind::Shadows => Some(Timed::Shadows),
                PassKind::Copy => Some(Timed::Copies),
            };
            frame.add(of, Committed::Pass(pass.command_buffer().retain()));
        }
        pass.commit();
    }
}

/// `v` as the word of a float.
fn float(v: f64) -> u32 {
    (v as f32).to_bits()
}

/// The threads of a threadgroup.
const THREADS: usize = (TILE * TILE) as usize;

/// The words of the images' buffer.
fn words_of(images: &Buffer) -> u32 {
    u32::try_from(images.length() / 4).unwrap_or(u32::MAX)
}

/// Where `image` lies: one that `pass` was opened for.
fn region(pass: &ImagePass<'_>, image: ImageId) -> ImageRegion {
    pass.region(image).expect("an image the pass names")
}

/// The one buffer that holds the images at `regions`.
fn buffer_of<'a>(mut regions: impl Iterator<Item = &'a ImageRegion>) -> &'a Buffer {
    let first = &regions.next().expect("a pass on at least one image").buffer;
    let same = regions.all(|r| std::ptr::eq(&*r.buffer, &**first));
    assert!(same, "a renderer's images are in one buffer");
    first
}

/// [`MetalPasses`] on their renderer.
pub struct OnMetal<'a> {
    passes: &'a mut MetalPasses,
    r: &'a mut MetalRenderer,
}

impl Passes for OnMetal<'_> {
    fn renderer(&mut self) -> &mut dyn Renderer {
        self.r
    }

    fn start_node(&mut self, node: NodeId, is_backdrop: bool, decisions: &Decisions) {
        if let Some(frame) = self.passes.frames.open() {
            frame.start_node(node, is_backdrop, decisions);
        }
    }

    fn end_node(&mut self) {
        if let Some(frame) = self.passes.frames.open() {
            frame.end_node();
        }
    }

    fn render_fragment(&mut self, frame: &Frame, input: ImageId) -> Result<(), Error> {
        let tiles = tiles(frame);
        // Never waited for: the passes that read it run after it.
        let render = self
            .r
            .render_to_image(frame, FRAGMENT_TILE, &frame.damage, input)?;
        // Without a damaged tile nothing was committed. A time of 0 for it
        // would make a frame that asked for nothing on the GPU wait for its
        // times, and name a render that the log and the work do not count.
        if tiles > 0
            && let Some(asked) = self.passes.frames.open()
        {
            asked.add(asked.render(), Committed::Render(render));
        }
        self.passes.log.fragment_renders += u64::from(tiles > 0);
        self.passes.log.fragment_tiles += tiles;
        Ok(())
    }

    fn blur(&mut self, job: &BlurJob) -> Result<(), Error> {
        let Some(stages) = BlurStages::new(job) else {
            return Ok(());
        };
        let reach = job.kernel.reach_texels();
        debug_assert!(reach.iter().all(|r| *r <= MOST_REACH), "{reach:?}");
        let passes = &mut *self.passes;
        let pass = self.r.image_pass(&[job.input], &[job.output])?;
        passes.hold_scratch(grown_scratch(
            passes.log.scratch_bytes,
            stages.scratch_bytes(),
        ));
        let (input, output) = (region(&pass, job.input), region(&pass, job.output));
        let images = buffer_of([&input, &output].into_iter());
        let encoder = compute_encoder(pass.command_buffer());

        let mut used = 0;
        let mut scratch = |stage: &Stage| {
            let plane = Plane::scratch(stage.over, used);
            used += stage.over.area() as u32;
            plane
        };
        let mut from = Plane::image(&input, job.input_at.map(|v| v << job.kernel.level));
        for stage in &stages.halved {
            let to = scratch(stage);
            let mut table = Table::default();
            table.stage(stage, &to, &from);
            passes.dispatch(&encoder, &passes.halve, images, &table);
            from = to;
        }
        let first = scratch(&stages.first);
        let output = Plane::image(&output, job.output_at);
        let [across, down] = &stages.weights;
        for (stage, to, from, weights, is_down) in [
            (&stages.first, &first, &from, across, false),
            (&stages.second, &output, &first, down, true),
        ] {
            let mut table = Table::default().with_weights(weights);
            table.down = is_down;
            table.stage(stage, to, from);
            passes.dispatch(&encoder, &passes.blur, images, &table);
        }
        encoder.endEncoding();
        passes.commit(pass, PassKind::Blur);

        let halvings = stages.halved.len() as u64;
        passes.log.halvings += halvings;
        passes.log.blurs += 2;
        passes.log.dispatches += halvings + 2;
        Ok(())
    }

    fn copy(&mut self, jobs: &[CopyJob]) -> Result<(), Error> {
        if jobs.is_empty() {
            return Ok(());
        }
        let passes = &mut *self.passes;
        let reads: Vec<ImageId> = jobs.iter().map(|j| j.from).collect();
        let writes: Vec<ImageId> = jobs.iter().map(|j| j.to).collect();
        let pass = self.r.image_pass(&reads, &writes)?;
        let regions = reads.iter().chain(&writes);
        let regions: Vec<ImageRegion> = regions.map(|i| region(&pass, *i)).collect();
        let (from, to) = regions.split_at(jobs.len());
        // A blur of one texel.
        let mut table = Table::default().with_weights(&[1.0]);
        for ((job, from), to) in jobs.iter().zip(from).zip(to) {
            let TexelRect { u0, v0, u1, v1 } = job.source;
            let [x0, y0, x1, y1] = [u0, v0, u1, v1].map(|v| v as i32);
            let [u, v] = job.at.map(|v| v as i32);
            // On the grid of `to` the source lies where it goes.
            let from = Plane::image(from, [u - x0, v - y0]);
            let rect = PixelRect::new(u, v, u + x1 - x0, v + y1 - y0);
            table.texels(rect, &Plane::image(to, [0, 0]), &from);
        }
        let encoder = compute_encoder(pass.command_buffer());
        passes.dispatch(&encoder, &passes.blur, buffer_of(regions.iter()), &table);
        encoder.endEncoding();
        passes.commit(pass, PassKind::Copy);
        passes.log.copies += 1;
        passes.log.dispatches += 1;
        Ok(())
    }

    fn shadows(&mut self, jobs: &[ShadowJob]) -> Result<(), Error> {
        if jobs.is_empty() {
            return Ok(());
        }
        let passes = &mut *self.passes;
        let writes: Vec<ImageId> = jobs.iter().map(|j| j.image).collect();
        let pass = self.r.image_pass(&[], &writes)?;
        let regions: Vec<ImageRegion> = writes.iter().map(|i| region(&pass, *i)).collect();
        let mut table = Table::default();
        for (job, region) in jobs.iter().zip(&regions) {
            table.shadow(job, region);
        }
        let encoder = compute_encoder(pass.command_buffer());
        passes.dispatch(&encoder, &passes.shadow, buffer_of(regions.iter()), &table);
        encoder.endEncoding();
        passes.commit(pass, PassKind::Shadows);
        passes.log.shadow_passes += 1;
        passes.log.dispatches += 1;
        Ok(())
    }

    fn release_scratch(&mut self) {
        self.passes.hold_scratch(0);
    }

    fn release_image(&mut self, image: ImageId) -> Result<(), Error> {
        self.r.release_image(image)
    }

    fn log(&self) -> PassLog {
        self.passes.log
    }
}
