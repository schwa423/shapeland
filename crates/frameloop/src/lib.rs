// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Double-buffer blit/render frame-loop state machine.
//!
//! Implements the loop of `design/002-rendering-harness.md`, generic over a
//! small blit-target trait so its logic is testable without a GPU. Boundary
//! rules: depends on `shapeland-damage` only; knows nothing of any concrete
//! renderer. The blit-forward stage (loop steps 3-4) is factored as a single
//! replaceable seam — see 002, "Decision: seam, not mode".
//!
//! Per frame, [`FrameLoop::frame`] performs the 002 loop:
//!
//! 1. Advance: pick this frame's target image round-robin; ages tick.
//! 2. Ask [`DamageHistory`] what to blit forward for the image's age.
//! 3. [`FrameOps::blit_forward`]: copy those regions `one_ago -> current`.
//! 4. Invariant hook: `current` is now pixel-identical to `one_ago`
//!    ([`FrameOps::check_blit_identity`]; steps 3-4 are the seam).
//! 5. [`FrameOps::render`]: draw this frame's damage into `current`.
//! 6. Record the damage in the history; the caller presents `current`.
//!
//! The one wrinkle the design leaves implicit: blit-forward is only
//! meaningful when `one_ago` holds a valid frame. Until the first frame has
//! been rendered there is nothing to copy *from*, so the loop escalates that
//! frame's render damage to [`Damage::Full`] instead of blitting garbage.

#![forbid(unsafe_code)]
#![no_std]

#[cfg(test)]
extern crate std;

pub use shapeland_damage as damage;

use damage::{Damage, DamageHistory};

/// Identifies one of the loop's `K` target images (0-based).
///
/// The loop only bookkeeps images; their storage (GPU textures, CPU grids)
/// belongs to the [`FrameOps`] implementor, which maps ids to that storage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageId(pub usize);

/// The pixel operations the loop drives each frame.
///
/// Implementors own the actual images. All damage passed in may extend
/// beyond the target bounds; implementors clamp (`Damage::iter_clamped` or
/// `Damage::disjoint`).
pub trait FrameOps {
    /// The seam (loop steps 3-4): copy the pixels covered by `damage` from
    /// `src` to `dst`, so that `dst` becomes pixel-identical to `src`.
    /// `Damage::Full` means copy the entire image. Never called with empty
    /// damage. A self-healing renderer port replaces this stage wholesale
    /// (002, Portability notes).
    fn blit_forward(&mut self, src: ImageId, dst: ImageId, damage: &Damage);

    /// Debug/test hook, called after blit-forward whenever the invariant is
    /// meaningful: `current` must now be pixel-identical to `one_ago`.
    /// Default is a no-op; tests assert, the harness's
    /// `SHAPELAND_CHECK_BLITS=1` mode does a readback compare.
    fn check_blit_identity(&mut self, current: ImageId, one_ago: ImageId) {
        let _ = (current, one_ago);
    }

    /// Loop step 5: draw this frame's damaged region into `dst`. Never
    /// called with empty damage.
    fn render(&mut self, dst: ImageId, damage: &Damage);
}

/// What one [`FrameLoop::frame`] call did, for presentation and counters.
#[derive(Clone, Copy, Debug)]
pub struct FrameReport {
    /// The image the frame was produced in; present this.
    pub current: ImageId,
    /// The region blit-forwarded into `current` (empty on the first frame).
    pub blit: Damage,
    /// The region rendered into `current`. May be `Full` even when the
    /// caller's damage was smaller (first frame, or history saturation).
    pub rendered: Damage,
}

/// Per-image bookkeeping: when (which frame) the image last held a rendered
/// frame, or `None` for fresh/garbage content.
#[derive(Clone, Copy, Debug)]
struct Slot {
    last_rendered: Option<u64>,
}

/// The double-buffer (or `K`-buffer) frame-loop state machine.
///
/// `K` is the number of target images the caller owns; 2 for the design/002
/// A/B scheme. The loop assigns frames to images round-robin, which makes
/// image ages deterministic (the point of owning the images; 002 "Image
/// strategy").
#[derive(Clone, Copy, Debug)]
pub struct FrameLoop<const K: usize> {
    slots: [Slot; K],
    history: DamageHistory<K>,
    /// The number of the frame the next `frame()` call produces (0-based).
    frame: u64,
}

impl<const K: usize> FrameLoop<K> {
    /// A fresh loop: all `K` images are assumed to hold garbage.
    pub const fn new() -> Self {
        const { assert!(K >= 2, "the blit-forward scheme needs at least two images") }
        Self {
            slots: [Slot {
                last_rendered: None,
            }; K],
            history: DamageHistory::new(),
            frame: 0,
        }
    }

    /// Forget everything; every image is garbage again. Call after anything
    /// that invalidates image contents wholesale (e.g. a resize recreated
    /// the textures).
    pub fn reset(&mut self) {
        *self = Self::new();
    }

    /// The number of frames produced so far.
    pub fn frames_produced(&self) -> u64 {
        self.frame
    }

    /// Runs one frame of the 002 loop. `frame_damage` is the region this
    /// frame's scene changes relative to the previous frame (scripted in M1,
    /// derived by the scene graph from M3 on).
    pub fn frame<Ops: FrameOps>(&mut self, ops: &mut Ops, frame_damage: Damage) -> FrameReport {
        let cur = (self.frame % K as u64) as usize;

        // one_ago is the image rendered in the previous frame; it is valid
        // iff a previous frame exists (we render into an image every frame).
        let (blit, rendered) = if self.frame == 0 {
            (Damage::EMPTY, Damage::Full)
        } else {
            let age = match self.slots[cur].last_rendered {
                Some(f) => (self.frame - f) as u32,
                None => u32::MAX,
            };
            (self.history.blit_damage(age), frame_damage)
        };

        if !blit.is_empty() {
            let one_ago = ImageId(((self.frame - 1) % K as u64) as usize);
            ops.blit_forward(one_ago, ImageId(cur), &blit);
            ops.check_blit_identity(ImageId(cur), one_ago);
        }
        if !rendered.is_empty() {
            ops.render(ImageId(cur), &rendered);
        }

        self.history.record(rendered);
        self.slots[cur].last_rendered = Some(self.frame);
        self.frame += 1;

        FrameReport {
            current: ImageId(cur),
            blit,
            rendered,
        }
    }
}

impl<const K: usize> Default for FrameLoop<K> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests;
