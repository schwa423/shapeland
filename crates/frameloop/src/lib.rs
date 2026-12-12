// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Double-buffer blit/render frame-loop state machine.
//!
//! Implements the loop of `design/002-rendering-harness.md`, generic over a
//! small blit-target trait so its logic is testable without a GPU. Boundary
//! rules: depends on `shapeland-damage` only; knows nothing of any concrete
//! renderer. The blit-forward stage (loop steps 3-4) is factored as a single
//! replaceable seam; see design/002, "Decision: seam, not mode".
//!
//! Per frame, [`FrameLoop::frame`] performs the design/002 loop:
//!
//! 1. Advance: pick this frame's target image round-robin; ages tick.
//! 2. Ask [`DamageHistory`] what to blit forward for the image's age.
//! 3. [`FrameOps::blit_forward`]: copy those regions `one_ago -> current`.
//! 4. Invariant hook: `current` is now pixel-identical to `one_ago`
//!    ([`FrameOps::check_blit_identity`]; steps 3-4 are the seam).
//! 5. [`FrameOps::render`]: draw this frame's damage into `current`.
//! 6. Record the damage in the history; the caller presents `current`.
//!
//! Why one blit, and always from `one_ago`: the image being reused
//! (`current`) is stale by every frame since it was last rendered, while
//! `one_ago` is already correct for all of them. So the loop does not repair
//! `current` frame by frame, nor walk a chain of older images repairing each
//! from its successor. It copies the *union* of the damage of the frames
//! `current` missed, in a single pass, straight from `one_ago`. Pixels
//! outside that union have not changed since `current` was last rendered, so
//! they are already right. With A/B buffering `current` missed exactly one
//! frame, so the union is just the previous frame's damage; with `K` images
//! it is the last `K - 1` frames'. [`DamageHistory::blit_damage`] computes
//! the union from the image's age.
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
    /// (design/002, "Portability notes").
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

/// A frame's position in this loop's sequence: 0 for the first frame after
/// creation or [`FrameLoop::reset`].
///
/// Kept distinct from image *ages*, which are differences between two frame
/// numbers, and private so callers keep their own frame counts without
/// confusing them with this one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct FrameNumber(u64);

impl FrameNumber {
    const FIRST: Self = Self(0);

    fn next(self) -> Self {
        Self(self.0 + 1)
    }

    /// The frame before this one, or `None` for the first frame.
    fn previous(self) -> Option<Self> {
        self.0.checked_sub(1).map(Self)
    }

    /// The image this frame is produced in: frames go to images round-robin.
    fn image<const K: usize>(self) -> ImageId {
        ImageId((self.0 % K as u64) as usize)
    }

    /// While this frame is being prepared, the age of an image whose last
    /// rendered frame was `then` (age 1 means `then` is the previous frame).
    fn age_of(self, then: FrameNumber) -> u32 {
        u32::try_from(self.0 - then.0).unwrap_or(u32::MAX)
    }
}

/// Per-image bookkeeping: the frame the image last held, or `None` for
/// fresh/garbage content.
#[derive(Clone, Copy, Debug)]
struct Slot {
    last_rendered: Option<FrameNumber>,
}

/// The double-buffer (or `K`-buffer) frame-loop state machine.
///
/// `K` is the number of target images the caller owns; 2 for the design/002
/// A/B scheme. The loop assigns frames to images round-robin, which makes
/// image ages deterministic (the point of owning the images; design/002,
/// "Image strategy").
#[derive(Clone, Copy, Debug)]
pub struct FrameLoop<const K: usize> {
    slots: [Slot; K],
    history: DamageHistory<K>,
    /// The frame the next `frame()` call produces.
    frame: FrameNumber,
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
            frame: FrameNumber::FIRST,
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
        self.frame.0
    }

    /// Runs one frame of the design/002 loop. `frame_damage` is the region this
    /// frame's scene changes relative to the previous frame (scripted in M1,
    /// derived by the scene graph from M3 on).
    pub fn frame<Ops: FrameOps>(&mut self, ops: &mut Ops, frame_damage: Damage) -> FrameReport {
        let now = self.frame;
        let current = now.image::<K>();

        // We render into an image every frame, so `one_ago` holds a valid
        // frame exactly when a previous frame exists.
        let (blit, rendered) = match now.previous() {
            None => (Damage::EMPTY, Damage::Full),
            Some(_) => {
                let age = match self.slots[current.0].last_rendered {
                    Some(then) => now.age_of(then),
                    None => u32::MAX,
                };
                (self.history.blit_damage(age), frame_damage)
            }
        };

        if let Some(previous) = now.previous()
            && !blit.is_empty()
        {
            // One accumulated blit from `one_ago`; see the module docs.
            let one_ago = previous.image::<K>();
            ops.blit_forward(one_ago, current, &blit);
            ops.check_blit_identity(current, one_ago);
        }
        if !rendered.is_empty() {
            ops.render(current, &rendered);
        }

        self.history.record(rendered);
        self.slots[current.0].last_rendered = Some(now);
        self.frame = now.next();

        FrameReport {
            current,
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
