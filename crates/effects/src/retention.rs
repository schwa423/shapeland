// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What of an effect is kept between frames and what a frame must compute
//! (design/022, section 4), and the damage where it lands (section 5).

use std::collections::BTreeMap;

use shapeland_damage::PixelRect;

use crate::limits::PENDING_RECTS;
use crate::rects::{Region, from_origin, onto_target};
use crate::{Grid, Kernel, NodeId, TexelRect, grow_damage};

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
    ///
    /// This is a rect, and all this crate can see of the clips. A clip
    /// *path* that changes and leaves the same rect changes pixels too: that
    /// damage is the caller's to add where the effect lands.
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
        let input = self.input.map_or(0, |r| r.area());
        let output = self.output.map_or(0, |t| t.0.area());
        input.saturating_add(output).saturating_mul(4)
    }
}

/// The record of every kept level: what it read, over which region, and the
/// damage since.
#[derive(Clone, Debug)]
pub struct Retention {
    slots: BTreeMap<Slot, Record>,
    /// Counts the calls of [`Retention::frame`], to order what was drawn.
    clock: u64,
}

/// What both levels read, besides pixels that damage tells of. Neither is
/// used, nor can it take a frame's damage, once this differs.
#[derive(Clone, Debug, PartialEq)]
struct Key {
    linear: [f64; 4],
    fraction: [f64; 2],
    target_scale: f64,
    /// Of a backdrop blur: what it reads and from where. What is beneath
    /// does not move with it, so a move changes what it reads.
    backdrop: Option<(Backdrop, [i32; 2])>,
}

impl Key {
    fn of(frame: &EffectFrame) -> Self {
        Self {
            linear: frame.linear,
            fraction: frame.fraction,
            target_scale: frame.target_scale,
            backdrop: match &frame.reads {
                Reads::Subtree => None,
                Reads::Backdrop(b) => Some((b.clone(), frame.origin)),
            },
        }
    }
}

/// One level: the region it covers and the part of it that cannot be used,
/// both from the effect's origin, in pixels or in texels.
#[derive(Clone, Debug)]
struct Made {
    over: PixelRect,
    /// Damaged since it was made, or never made; at times more than that
    /// ([`PENDING_RECTS`]).
    pending: Region,
}

impl Made {
    fn damage(&mut self, by: PixelRect) {
        self.pending.add(by.intersection(self.over));
        self.pending.coarsen(PENDING_RECTS);
    }

    fn mostly_pending(&self) -> bool {
        self.pending.area() > self.over.area() / 2
    }

    /// The part of `needed` that must be made.
    fn missing(level: Option<&Self>, needed: PixelRect) -> Region {
        let mut missing = Region::of(needed);
        if let Some(level) = level {
            missing.remove(level.over);
            for pending in level.pending.rects() {
                missing.add(pending.intersection(needed));
            }
        }
        missing
    }
}

/// What an effect put on its target in a frame, apart from its [`Key`].
#[derive(Clone, Copy, Debug)]
struct Shown {
    draw: Draw,
    kernel: Kernel,
    origin: [i32; 2],
    opacity: f32,
    /// Where, not cut to what the target needs. Empty if nothing is seen.
    area: PixelRect,
}

impl Shown {
    fn of(frame: &EffectFrame) -> Self {
        let area = match frame.draw {
            Draw::Effect | Draw::Input if !is_seen(frame.opacity) => PixelRect::EMPTY,
            Draw::Effect => frame.whole_output(),
            Draw::Input => frame.bounds.intersection(frame.clip),
            Draw::Nothing => PixelRect::EMPTY,
        };
        Self {
            draw: frame.draw,
            kernel: frame.kernel,
            origin: frame.origin,
            opacity: frame.opacity,
            area,
        }
    }

    /// Whether, without damage and with one key, both show the same.
    fn same_as(&self, other: &Self) -> bool {
        self.draw == other.draw
            && (self.kernel == other.kernel || self.draw != Draw::Effect)
            && self.origin == other.origin
            && self.opacity == other.opacity
            && self.area == other.area
    }
}

fn is_seen(opacity: f32) -> bool {
    opacity > 0.0
}

/// What is known of one slot.
#[derive(Clone, Debug)]
struct Record {
    /// Of the latest frame, and so of both levels.
    key: Key,
    input: Option<Made>,
    /// With the parameters it was made with.
    output: Option<(Kernel, Made)>,
    /// What the latest frame showed.
    shown: Shown,
    /// Whether the latest frame needed the output.
    drawn: bool,
    /// The clock at the latest frame that did.
    last_drawn: u64,
}

impl Record {
    fn kept(&self) -> Kept {
        Kept {
            input: self.input.as_ref().map(|made| made.over),
            output: self.output.as_ref().map(|(_, made)| TexelRect(made.over)),
        }
    }

    /// Tells both levels of damage, a rect from the effect's origin.
    fn damage(&mut self, by: PixelRect) {
        if let Some(input) = &mut self.input {
            input.damage(by);
        }
        if let Some((kernel, output)) = &mut self.output {
            // Its texels depend on what its own kernel read, whatever the
            // kernel of this frame is.
            let grid = Grid {
                origin: [0, 0],
                level: kernel.level,
            };
            let texels = grid.texels_touched(by).grown(kernel.reach_texels());
            output.damage(texels.0);
        }
    }

    /// Makes what the frame needs of both levels, which then cover just
    /// that: the input's pixels, from the effect's origin, and the texels.
    fn make(&mut self, frame: &EffectFrame) -> (Vec<PixelRect>, Vec<PixelRect>) {
        let regions = frame.regions();
        let grid = Grid {
            origin: [0, 0],
            level: frame.kernel.level,
        };

        let made_so = self.output.take().filter(|(k, _)| *k == frame.kernel);
        let texels = Made::missing(made_so.as_ref().map(|(_, m)| m), regions.output.0);

        // The input is rendered only where a missing texel reads it. The
        // rest of what it misses stays pending until one does.
        let needed = from_origin(regions.input, frame.origin);
        let mut pending = Made::missing(self.input.as_ref(), needed);
        let mut pixels = Vec::new();
        for missing in texels.rects() {
            let read = TexelRect(*missing).grown(frame.kernel.reach_texels());
            pixels.extend(pending.take(grid.pixels(read)));
        }
        pending.coarsen(PENDING_RECTS);

        self.input = Some(Made {
            over: needed,
            pending,
        });
        let output = Made {
            over: regions.output.0,
            pending: Region::default(),
        };
        self.output = Some((frame.kernel, output));
        (pixels, texels.into_rects())
    }

    fn drop_mostly_pending(&mut self) {
        self.input.take_if(|made| made.mostly_pending());
        self.output.take_if(|(_, made)| made.mostly_pending());
    }
}

/// Section 5's table: the damage where an effect lands. `before` is as the
/// frame before left it.
fn landing(
    before: Option<&Record>,
    key: &Key,
    now: &Shown,
    damage: &[PixelRect],
) -> Vec<PixelRect> {
    let one = |d: &PixelRect| match now.draw {
        Draw::Effect => grow_damage(*d, now.origin, &now.kernel, now.area).landing,
        Draw::Input | Draw::Nothing => d.intersection(now.area),
    };
    let mut landing: Vec<PixelRect> = match before {
        Some(b) if b.key == *key && b.shown.same_as(now) => damage.iter().map(one).collect(),
        Some(b) if b.shown.area != now.area => vec![b.shown.area, now.area],
        _ => vec![now.area],
    };
    landing.retain(|r| !r.is_empty());
    landing
}

impl Default for Retention {
    fn default() -> Self {
        Self::new()
    }
}

impl Retention {
    /// Holds nothing.
    pub fn new() -> Self {
        Self {
            slots: BTreeMap::new(),
            clock: 0,
        }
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
        self.clock += 1;
        let key = Key::of(frame);
        let shown = Shown::of(frame);
        let before = self.slots.remove(&slot);
        let landing = landing(before.as_ref(), &key, &shown, &frame.damage);

        let same_key = before.filter(|record| record.key == key);
        let mut record = same_key.unwrap_or(Record {
            key,
            input: None,
            output: None,
            shown,
            drawn: false,
            last_drawn: 0,
        });
        record.shown = shown;
        for damage in &frame.damage {
            record.damage(from_origin(*damage, frame.origin));
        }

        let mut work = Work {
            landing,
            ..Work::default()
        };
        record.drawn = frame.draw == Draw::Effect
            && is_seen(frame.opacity)
            && !frame.regions().visible.is_empty();
        if record.drawn {
            record.last_drawn = self.clock;
            let (pixels, texels) = record.make(frame);
            let on_target = |r| onto_target(r, frame.origin);
            work.input = pixels.into_iter().map(on_target).collect();
            work.output = texels.into_iter().map(TexelRect).collect();
        }
        record.drop_mostly_pending();
        self.slots.insert(slot, record);
        work
    }

    /// Drops one level. The other keeps its own record.
    pub fn drop_level(&mut self, slot: Slot, level: Level) {
        if let Some(record) = self.slots.get_mut(&slot) {
            match level {
                Level::Input => record.input = None,
                Level::Output => record.output = None,
            }
        }
    }

    /// Forgets a slot whose effect no longer exists. Returns the damage: where
    /// the effect was last shown, in the target's pixels, empty if nowhere.
    pub fn forget(&mut self, slot: Slot) -> PixelRect {
        let forgotten = self.slots.remove(&slot);
        forgotten.map_or(PixelRect::EMPTY, |record| record.shown.area)
    }

    /// Drops levels of effects not drawn in their latest frame, the least
    /// recently drawn first, until those left hold at most `free` bytes.
    /// Levels of drawn effects stay.
    pub fn trim(&mut self, free: u64) {
        let mut undrawn: Vec<&mut Record> = self.slots.values_mut().filter(|r| !r.drawn).collect();
        undrawn.sort_by_key(|r| r.last_drawn);
        let mut held: u64 = undrawn.iter().map(|r| r.kept().bytes()).sum();
        for record in undrawn {
            // The input first: it is the larger, and an output alone is still
            // a hit.
            for level in [Level::Input, Level::Output] {
                if held <= free {
                    return;
                }
                held -= record.kept().bytes();
                match level {
                    Level::Input => record.input = None,
                    Level::Output => record.output = None,
                }
                held += record.kept().bytes();
            }
        }
    }

    /// What is held for a slot.
    pub fn kept(&self, slot: Slot) -> Kept {
        self.slots.get(&slot).map(Record::kept).unwrap_or_default()
    }
}
