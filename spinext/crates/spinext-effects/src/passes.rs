// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What effects ask of the passes that compute them.

use shapeland_effects::{Decisions, Kernel, NodeId, TexelRect as Texels};
use spinext_core::{Error, Frame, ImageId, Renderer, TexelRect, TileSize};

/// The tile size fragments are rendered with, and the unit of
/// [`PassLog::fragment_tiles`].
pub const FRAGMENT_TILE: TileSize = TileSize::T16;

/// Texels of a blur's output (level one) to compute from its input (level
/// two), design/022 section 4, way (A): the input is halved `kernel.level`
/// times and blurred one way and then the other.
///
/// Positions are texels of the effect's grid: texel (0, 0) has its first
/// corner at the effect's origin, and a texel is 2^`kernel.level` pixels a
/// side.
///
/// **A texel's value depends on the grid and on the pixels within
/// `kernel.reach_texels()` texels of it, and on nothing else**: not on the
/// images' sizes or places, nor on what else the job computes. So a texel
/// computed alone has the bytes it has when all are computed (P8).
#[derive(Clone, Debug, PartialEq)]
pub struct BlurJob {
    /// The input: a colour image of pixels, a whole number of texels wide
    /// and high. What lies outside it is transparent.
    pub input: ImageId,
    /// The texel whose first pixel is the input's first.
    pub input_at: [i32; 2],
    /// The output: a colour image, one of its texels a texel.
    pub output: ImageId,
    /// The texel that is the output's first.
    pub output_at: [i32; 2],
    /// Sigma in pixels and the level. What enlarging by 2^level and the
    /// halvings add is taken off sigma by the passes (D-114; 1/4 of a
    /// square texel together at level 1 and up, nothing at 0). It reaches at
    /// most [`crate::MOST_REACH`] texels.
    pub kernel: Kernel,
    /// The texels to compute, all inside the output. The others are left as
    /// they are.
    pub texels: Vec<Texels>,
}

/// Texels copied unchanged from one colour image to another: what is still
/// good of a level whose image no longer holds the region needed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CopyJob {
    /// The image read.
    pub from: ImageId,
    /// The texels read.
    pub source: TexelRect,
    /// The image written: another one.
    pub to: ImageId,
    /// Where the first texel goes.
    pub at: [u32; 2],
}

/// The whole coverage image of a soft shadow (design/022, section 3a): a
/// rounded rectangle's inside, 255, and outside, 0, blurred and read at the
/// texels' centres. Lengths are in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowJob {
    /// The coverage image, all of which is written.
    pub image: ImageId,
    /// The rectangle's first corner, from the image's.
    pub corner: [f64; 2],
    /// Its width and height.
    pub size: [f64; 2],
    /// Its corners' radius, at most half the shorter side.
    pub radius: f64,
    /// The sigma evaluated: what enlarging the image adds is already taken
    /// off it.
    pub sigma: f64,
    /// A texel is 2^level pixels a side.
    pub level: u8,
}

/// What was done since the passes were made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PassLog {
    /// Fragments rendered; one that damages nothing is not made.
    pub fragment_renders: u64,
    /// The tiles of [`FRAGMENT_TILE`] they wrote, each once a render.
    pub fragment_tiles: u64,
    /// Passes that halved.
    pub halvings: u64,
    /// Passes that blurred one way.
    pub blurs: u64,
    /// Passes that evaluated shadows.
    pub shadow_passes: u64,
    /// Passes that copied texels ([`Passes::copy`]).
    pub copies: u64,
    /// GPU dispatches of the four kinds of pass above: one a pass, however
    /// many rects or images it writes. 0 on the CPU.
    pub dispatches: u64,
    /// The bytes of scratch held now, at eight a texel: also on the CPU,
    /// for what the GPU would hold.
    pub scratch_bytes: u64,
}

impl PassLog {
    /// The passes design/022 counts (P1 to P3): fragment renders, halvings,
    /// blurs one way and shadows. Copies are apart.
    pub fn passes(&self) -> u64 {
        self.fragment_renders + self.halvings + self.blurs + self.shadow_passes
    }

    /// What was counted after `start`, an earlier log of the same passes.
    /// The scratch is what is held now.
    #[must_use]
    pub fn since(&self, start: &Self) -> Self {
        Self {
            fragment_renders: self.fragment_renders - start.fragment_renders,
            fragment_tiles: self.fragment_tiles - start.fragment_tiles,
            halvings: self.halvings - start.halvings,
            blurs: self.blurs - start.blurs,
            shadow_passes: self.shadow_passes - start.shadow_passes,
            copies: self.copies - start.copies,
            dispatches: self.dispatches - start.dispatches,
            scratch_bytes: self.scratch_bytes,
        }
    }
}

/// The passes of effects on the images of one renderer.
///
/// Everything happens in call order, and a later render that draws an
/// image sees what was written to it. No call waits for the GPU but where
/// the renderer's own calls do. A call that fails leaves the images it
/// writes with texels that must not be used.
pub trait Passes {
    /// The renderer: for rasters, for new images, and for the frame.
    fn renderer(&mut self) -> &mut dyn Renderer;

    /// The renders and the blurs asked for from here to the next such call,
    /// or to [`Self::end_node`], are for `node`, which is a `BackdropBlur` or
    /// a `Blur` and is drawn by `decisions`. Passes that time what a frame
    /// asks for name the times by it; for others it is nothing. Passes that
    /// wrap others hand it on, or those have times without a name. (It has a
    /// body, so that wrappers that nobody asks for times need not.)
    fn start_node(&mut self, node: NodeId, is_backdrop: bool, decisions: &Decisions) {
        let _ = (node, is_backdrop, decisions);
    }

    /// The renders and the blurs from here on are for no node, until the next
    /// [`Self::start_node`]. [`crate::Blurs::frame`] and
    /// [`crate::Backdrops::frame`] end theirs, also on an error: what a
    /// caller asks for next by itself would else be told as the last node's.
    fn end_node(&mut self) {}

    /// Renders `frame` by its own damage into `input`, a colour image of the
    /// frame's size, with [`FRAGMENT_TILE`] (design/022, call A). The image
    /// is then read by [`Self::blur`] and [`Self::copy`] alone: no frame
    /// may draw it, since the CPU form keeps its texels to itself.
    fn render_fragment(&mut self, frame: &Frame, input: ImageId) -> Result<(), Error>;

    /// One blur: `kernel.level` halvings and two passes one way each.
    /// Nothing for no texels.
    fn blur(&mut self, job: &BlurJob) -> Result<(), Error>;

    /// Copies, all in one pass. No job reads what another writes.
    fn copy(&mut self, jobs: &[CopyJob]) -> Result<(), Error>;

    /// The images of shadows, all in one pass, however many (P3). Nothing
    /// for none.
    fn shadows(&mut self, jobs: &[ShadowJob]) -> Result<(), Error>;

    /// Lets go of the scratch; the next blur makes its own. [`Self::log`]
    /// tells what is held.
    fn release_scratch(&mut self);

    /// Releases an image on the renderer and forgets what is held for it
    /// here. Every image a job named is released through this.
    fn release_image(&mut self, image: ImageId) -> Result<(), Error>;

    /// What was done since the passes were made.
    fn log(&self) -> PassLog;
}
