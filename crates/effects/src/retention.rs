// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What of an effect is kept between frames and what a frame must compute
//! (design/022, section 4), and the damage where it lands (section 5).

use shapeland_damage::PixelRect;

use crate::{Kernel, NodeId, TexelRect};

/// What a frame is drawn to. An effect keeps its levels for each apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Surface {
    /// A display.
    Display(u32),
    /// A capture.
    Capture(u32),
}

/// One effect on one surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Slot {
    /// The effect's node.
    pub effect: NodeId,
    /// Where it is seen.
    pub surface: Surface,
}

/// The two levels kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// Level two: the fragment (or what is beneath a backdrop) as pixels,
    /// at full size (Q7, answer A).
    Input,
    /// Level one: the blurred result, in texels.
    Output,
}

/// How an effect is drawn in a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Draw {
    /// With its effect.
    Effect,
    /// As its unmodified input: a fallback, or a sigma too small to matter.
    Input,
    /// Not at all: the node is hidden.
    Nothing,
}

/// What an effect reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reads {
    /// Its own subtree.
    Subtree,
    /// What is drawn beneath it.
    Backdrop(Backdrop),
}

/// What a backdrop blur reads, besides pixels. Any difference is a change
/// of what it read; so is any move.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Backdrop {
    /// Its backdrop root ([`crate::backdrop_root`]).
    pub root: NodeId,
    /// How many session roots its embedders' grants let it read past.
    pub grant: u32,
    /// The clip path that is its region: identity and revision.
    pub clip: (u64, u64),
    /// What is drawn beneath it up to the root, back to front.
    pub beneath: Vec<NodeId>,
}

/// An effect in one frame. Every rect is in pixels of the target it is
/// drawn into, which for an effect inside another is the enclosing effect's
/// own grid, so that moving the enclosing one moves nothing in it.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectFrame {
    /// How it is drawn ([`crate::decide`]).
    pub draw: Draw,
    /// What it reads.
    pub reads: Reads,
    /// The 2 × 2 part of its transform.
    pub linear: [f64; 4],
    /// The fraction of its position on the target's grid.
    pub fraction: [f64; 2],
    /// The scale of the target.
    pub target_scale: f64,
    /// Its parameters.
    pub kernel: Kernel,
    /// The whole part of its position.
    pub origin: [i32; 2],
    /// The subtree's bounds, or a backdrop blur's region.
    pub bounds: PixelRect,
    /// What the clips between it and the target leave: its node's own and
    /// those above, up to the enclosing effect or, with none, all of them
    /// and the viewports.
    pub clip: PixelRect,
    /// The region of the target this frame needs: the enclosing effect's
    /// [`crate::Regions::input`] or the display.
    pub target: PixelRect,
    /// The opacity it is drawn with; at zero nothing need be computed.
    pub opacity: f32,
    /// What changed in what it reads since the last frame, laid out at this
    /// frame's origin. It includes the [`Work::landing`] of the effects
    /// inside.
    pub damage: Vec<PixelRect>,
}

/// What a frame does for one effect.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Work {
    /// The pixels of the input to render, in the target's pixels. Empty on
    /// a hit.
    pub input: Vec<PixelRect>,
    /// The texels of the output to compute from the input. Empty on a hit.
    pub output: Vec<TexelRect>,
    /// The damage where the effect lands, in the target's pixels. It is cut
    /// by [`EffectFrame::clip`] but not by [`EffectFrame::target`]: an
    /// enclosing effect may keep more than this frame needs.
    pub landing: Vec<PixelRect>,
}

/// What is held for a slot, for tests and a debug query. Regions are those
/// recorded, pending damage included.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    /// The input's region, in pixels from the effect's origin.
    pub input: Option<PixelRect>,
    /// The output's region.
    pub output: Option<TexelRect>,
}

impl Kept {
    /// The bytes held, at four a texel of either level.
    pub fn bytes(&self) -> u64 {
        todo!("e4")
    }
}

/// The record of every kept level: what it read, over which region, and the
/// damage since.
#[derive(Clone, Debug)]
pub struct Retention {
    _private: (),
}

impl Default for Retention {
    fn default() -> Self {
        Self::new()
    }
}

impl Retention {
    /// Holds nothing.
    pub fn new() -> Self {
        todo!("e4")
    }

    /// Takes an effect through one frame. It is called once a frame for
    /// every effect of the scene, also for one hidden, scrolled off, at
    /// opacity zero or fallen back, since damage arrives whether or not the
    /// effect is drawn.
    ///
    /// The caller carries the work out in the same frame: afterwards both
    /// levels count as made over what was asked for. A level is used only
    /// where what it read is what this frame would read, inside its region,
    /// with no damage pending; damage to the output is grown with the
    /// parameters the output was made with. A level with damage pending on
    /// over half its region is dropped.
    pub fn frame(&mut self, slot: Slot, frame: &EffectFrame) -> Work {
        let _ = (slot, frame);
        todo!("e4")
    }

    /// Drops one level. The other keeps its own record.
    pub fn drop_level(&mut self, slot: Slot, level: Level) {
        let _ = (slot, level);
        todo!("e4")
    }

    /// Forgets a slot whose effect no longer exists.
    pub fn forget(&mut self, slot: Slot) {
        let _ = slot;
        todo!("e4")
    }

    /// Drops levels of effects not drawn in their latest frame, the least
    /// recently drawn first, until those left hold at most `free` bytes.
    /// Levels of drawn effects stay.
    pub fn trim(&mut self, free: u64) {
        let _ = free;
        todo!("e4")
    }

    /// What is held for a slot.
    pub fn kept(&self, slot: Slot) -> Kept {
        let _ = slot;
        todo!("e4")
    }
}
