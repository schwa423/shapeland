// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The effect `Blur` with its two kept levels (design/022, sections 1, 4
//! and 5): the input at full size, rendered from the node's content, and
//! the output at the working scale, drawn enlarged as an image item.
//!
//! `shapeland-effects` decides: the regions, the charge, which level is
//! good where, how damage grows and what is let go
//! (`EffectFrame::regions`, `blur_charge`, `Retention`). This module turns
//! nodes into its `EffectFrame`s, from the outermost in for the regions and
//! from the innermost out for the work, carries the work out by [`Passes`],
//! and holds the images.
//!
//! **An image's size and place are a function of its level's region alone**
//! (P4): the region rounded out, from the effect's origin, to multiples of
//! 16 texels for the output, and of 16 pixels for the input, whose texels
//! are pixels. From m = 5 up the input's region is whole multiples of 2^m
//! pixels, more than 16, and is taken as it is; so an input always holds
//! whole texels. Where the rounded region changes, another image takes its
//! place and what is still good is copied.

use std::collections::{BTreeMap, BTreeSet};

use shapeland_damage::PixelRect;
use shapeland_effects::{
    Decisions, Draw, EffectEntry, EffectFrame, Entry, Kernel, Level, Limits, NodeId, NodeWork,
    Reads, Region, Regions, Retention, Slot, Surface, Verdict, Work, blur_charge, draws_input,
    working_level,
};
use spinext_core::limits::{
    MAX_INSTANCE_OFFSET, MAX_PAINT_ENLARGEMENT, MAX_PAINT_ORIGIN, MAX_PREPARED_COORDINATE,
    MAX_SURFACE_DIMENSION, SUBPIXELS_PER_PIXEL,
};
use spinext_core::{
    Color, Error, Fill, FillRule, Frame, Group, GroupClip, ImageDesc, ImageId, ImageKind, Instance,
    Paint, Path, RasterId, Rect, SurfaceSize, TexelRect, Transform, prepare,
};

use crate::costs::{Remade, work_of};
use crate::{BlurJob, CopyJob, MOST_REACH, Passes};

/// A node with a `Blur` in one frame.
///
/// Its place is in pixels of what it is drawn into: of the surface, or from
/// the origin of the blur it is inside, whether or not that one falls back.
///
/// A shape in it whose offset is past the renderer's limit, in the image or on
/// the surface it is drawn into, is left out: no pixel of it can be reached.
#[derive(Clone, Debug, PartialEq)]
pub struct BlurNode {
    /// The node, once a frame.
    pub node: NodeId,
    /// Sigma along x and y, in the node's own units.
    pub sigma: [f64; 2],
    /// Pixels a unit of the node: a uniform scale, more than 0.
    pub scale: f64,
    /// The whole pixel its origin is in.
    pub origin: [i32; 2],
    /// The fraction beyond it. The content's rasters are made at it and at
    /// the scale by the caller; here both are but part of what is read.
    pub fraction: [f64; 2],
    /// The opacity it is drawn with.
    pub opacity: u8,
    /// What its own clip and those above it leave, up to the blur it is
    /// inside.
    pub clip: Rect,
    /// Whether it is drawn at all.
    pub visible: bool,
    /// The bounds of its instances, in pixels from its origin. What the
    /// blurs inside add is added here.
    pub bounds: Rect,
    /// What is in it, back to front.
    pub content: Vec<Content>,
    /// Where its instances differ from the last frame that was taken, in
    /// pixels from its origin; empty for a node that was not in it. What
    /// the blurs inside damage is added here.
    pub damage: Vec<Rect>,
}

/// An item in a [`BlurNode`]. Its place is in pixels from the node's
/// origin.
#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    /// A raster with its colour. Its group is 0. One whose offset is past the
    /// renderer's limit where it is drawn is left out: no pixel of it can be
    /// reached.
    Instance(Instance),
    /// Another blur.
    Blur(BlurNode),
}

/// How much of a blur's two levels a frame made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Made {
    /// Nothing: all that the frame needed was kept.
    Nothing,
    /// Some of it. A new sigma is this, for as long as any of the input it
    /// needs is kept: the output is then made whole and the input is not.
    Part,
    /// All that the frame needed of both levels.
    Whole,
}

/// What [`Blurs::frame`] gives.
#[derive(Clone, Debug)]
pub struct BlurFrame {
    /// How every blur given was drawn, those inside others too, in no
    /// order. `Draw::Input` for a fallback and for a sigma too small.
    pub drawn: Vec<(NodeId, Draw)>,
    /// How much was made for every blur drawn with its effect, in no order.
    pub made: Vec<(NodeId, Made)>,
    /// Where the blurs differ from the last frame taken, in pixels of the
    /// surface. Empty when nothing differs.
    pub damage: Vec<Rect>,
    /// What each node given is drawn as.
    items: Vec<Option<Item>>,
    /// Of every blur drawn with its effect.
    remade: Vec<Remade>,
}

impl BlurFrame {
    /// What the frame made for every blur drawn with its effect, once each,
    /// in no order, by the `decisions` it was taken with: all 0 where all
    /// was kept. Where nothing was, area and passes are those of the charge,
    /// and the bytes are more only by what images are rounded out by. An
    /// image created to take another's place counts in the bytes, and the
    /// copy into it is no pass; what is made anew in an image that stays is
    /// no bytes.
    ///
    /// # Panics
    ///
    /// If `decisions` have no charge for one of them.
    pub fn work(&self, decisions: &Decisions) -> Vec<NodeWork> {
        work_of(&self.remade, decisions)
    }

    /// Adds the `i`-th node given in front of what `frame`, of the
    /// surface's size, holds: its output as an image item with its opacity,
    /// or its content in a group; nothing if nothing of it is seen.
    pub fn push(&self, i: usize, frame: &mut Frame) {
        if let Some(item) = &self.items[i] {
            let place = Place {
                at: [0, 0],
                clip: pixels(Rect::of_surface(frame.size)),
                group: 0,
            };
            item.push(place, frame);
        }
    }
}

/// What a node, or a part of its content, is drawn as. Places are in pixels
/// of what the item is in.
#[derive(Clone, Debug)]
pub(crate) enum Item {
    /// A raster.
    Instance(Instance),
    /// A blur's output, enlarged.
    Output {
        image: HeldImage,
        /// Where its first texel's first pixel lands.
        at: [i32; 2],
        level: u8,
        opacity: u8,
        clip: PixelRect,
        /// A raster that covers whatever the output is drawn into.
        cover: RasterId,
    },
    /// A blur's content without the effect.
    Input {
        origin: [i32; 2],
        opacity: u8,
        clip: PixelRect,
        content: Vec<Item>,
    },
}

/// Where an item is drawn in a frame.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Place {
    /// The pixel its places are counted from.
    pub at: [i32; 2],
    pub clip: PixelRect,
    pub group: u32,
}

impl Item {
    /// Adds the item in front of what `frame` holds, but for what `place`
    /// cuts off entirely and for a raster [`is_far_off`].
    pub(crate) fn push(&self, place: Place, frame: &mut Frame) {
        let cut = |clip: PixelRect| {
            let clip = moved(clip, place.at).intersection(place.clip);
            (!clip.is_empty()).then_some(clip)
        };
        match self {
            Self::Instance(instance) => {
                let Some(clip) = cut(pixels(instance.clip)) else {
                    return;
                };
                let offset = [
                    instance.dx.saturating_add(place.at[0]),
                    instance.dy.saturating_add(place.at[1]),
                ];
                if is_far_off(offset) {
                    return;
                }
                let [dx, dy] = offset;
                frame.instances.push(Instance {
                    dx,
                    dy,
                    clip: rect(clip),
                    group: place.group,
                    ..*instance
                });
            }
            Self::Output {
                image,
                at,
                level,
                opacity,
                clip,
                cover,
            } => {
                let Some(clip) = cut(*clip) else {
                    return;
                };
                let [width, height] = image.size;
                frame.paints.push(Paint {
                    instance: frame.instances.len() as u32,
                    image: image.image,
                    source: TexelRect::new(0, 0, width, height),
                    ax: at[0] + place.at[0],
                    ay: at[1] + place.at[1],
                    m: *level,
                    opaque: false,
                });
                frame.instances.push(Instance {
                    raster: *cover,
                    dx: 0,
                    dy: 0,
                    color: Color::WHITE,
                    opacity: *opacity,
                    clip: rect(clip),
                    group: place.group,
                });
            }
            Self::Input {
                origin,
                opacity,
                clip,
                content,
            } => {
                let Some(clip) = cut(*clip) else {
                    return;
                };
                frame.groups.push(Group {
                    parent: place.group,
                    opacity: *opacity,
                    clip: None,
                });
                let inside = Place {
                    at: [0, 1].map(|i| place.at[i].saturating_add(origin[i])),
                    clip,
                    group: frame.groups.len() as u32,
                };
                content.iter().for_each(|item| item.push(inside, frame));
            }
        }
    }
}

/// An image held for one level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeldImage {
    /// The image, of four bytes a texel.
    pub image: ImageId,
    /// Its width and height.
    pub size: [u32; 2],
}

impl HeldImage {
    /// Its bytes.
    pub fn bytes(&self) -> u64 {
        4 * u64::from(self.size[0]) * u64::from(self.size[1])
    }
}

/// The images held for a node.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    /// Level two.
    pub input: Option<HeldImage>,
    /// Level one.
    pub output: Option<HeldImage>,
}

/// An image held and what it holds, from the effect's origin: pixels of the
/// input, texels of the output.
#[derive(Clone, Copy, Debug)]
struct Placed {
    image: HeldImage,
    over: PixelRect,
}

/// The images of a node.
#[derive(Clone, Copy, Debug, Default)]
struct Images {
    input: Option<Placed>,
    output: Option<Placed>,
}

/// A node in one frame.
pub(crate) struct Plan<'a> {
    node: &'a BlurNode,
    /// The blur it is inside and those inside it, back to front, by their
    /// places among the frame's plans.
    parent: Option<usize>,
    inside: Vec<usize>,
    /// Whether its sigma is too small to matter.
    is_small: bool,
    /// Whether the passes can blur by its sigma and images can hold it.
    is_within_size: bool,
    /// Whether anything of it is seen.
    pub is_seen: bool,
    pub frame: EffectFrame,
    pub regions: Regions,
}

impl Plan<'_> {
    pub(crate) fn node(&self) -> NodeId {
        self.node.node
    }

    /// How it is drawn: not at all if nothing of it is seen, whatever its
    /// record is told.
    pub(crate) fn shown(&self) -> Draw {
        if self.is_seen {
            self.frame.draw
        } else {
            Draw::Nothing
        }
    }

    pub(crate) fn is_drawn(&self) -> bool {
        self.shown() == Draw::Effect
    }

    /// What this frame needs of a level, from the origin.
    fn needed(&self, level: Level) -> PixelRect {
        match level {
            Level::Input => moved(self.regions.input, back(self.node.origin)),
            Level::Output => self.regions.output.0,
        }
    }

    /// What `work` makes, with images created for it of `bytes`. The rects
    /// of a level do not overlap.
    fn remade(&self, work: &Work, bytes: u64) -> Remade {
        let area: u64 = work.input.iter().map(|r| r.area()).sum();
        let is_blurred = work.output.iter().any(|t| !t.0.is_empty());
        let blur = if is_blurred {
            u64::from(self.frame.kernel.level) + 2
        } else {
            0
        };
        Remade {
            node: self.node.node,
            area,
            passes: u64::from(area > 0) + blur,
            bytes,
        }
    }

    /// How much of what it needs `work` makes. The rects of a level do not
    /// overlap.
    fn made(&self, work: &Work) -> Made {
        let input: u64 = work.input.iter().map(|r| r.area()).sum();
        let output: u64 = work.output.iter().map(|t| t.0.area()).sum();
        if input == 0 && output == 0 {
            return Made::Nothing;
        }
        let Regions {
            input: pixels,
            output: texels,
            ..
        } = self.regions;
        if input >= pixels.area() && output >= texels.0.area() {
            Made::Whole
        } else {
            Made::Part
        }
    }

    /// The scratch it is charged.
    pub(crate) fn scratch(&self) -> u64 {
        blur_charge(&self.regions, self.frame.kernel.level).scratch
    }

    /// The bytes of the images of both levels.
    pub(crate) fn image_bytes(&self) -> u64 {
        let levels = [Level::Input, Level::Output].map(|level| self.needed(level));
        levels
            .map(|needed| 4 * held_over(needed).area())
            .iter()
            .sum()
    }

    /// Adds what the blurs inside damaged, in pixels from the origin.
    fn damage(&mut self, landing: &[PixelRect]) {
        let onto_target = landing.iter().map(|r| moved(*r, self.node.origin));
        self.frame.damage.extend(onto_target);
    }
}

/// The blurs of one surface and what is kept of them on one renderer. Every
/// call must be given the same [`Passes`].
///
/// A node that is not given is forgotten: its images are released, and
/// where it was shown is damage of what it was drawn into.
#[derive(Debug)]
pub struct Blurs {
    surface: SurfaceSize,
    limits: Limits,
    pub(crate) kept: Retention,
    images: BTreeMap<NodeId, Images>,
    /// Images no level uses any more, to be released.
    stale: Vec<ImageId>,
    /// The bytes of all images ever created.
    created: u64,
    /// The blurs of the last frame given, and which one each was inside.
    pub(crate) parents: BTreeMap<NodeId, Option<NodeId>>,
    /// [`Self::reserve_scratch`].
    reserved: u64,
    /// The damage not given yet: of frames that ended in an error.
    pub(crate) owed: Vec<PixelRect>,
    /// A box from (0, 0) that images are drawn through, and its size.
    cover: Option<(RasterId, [u32; 2])>,
}

impl Blurs {
    /// Holds nothing. Of `limits` only the least sigma is read here: the
    /// others are the caller's, for `decide`.
    pub fn new(surface: SurfaceSize, limits: Limits) -> Self {
        Self {
            surface,
            limits,
            kept: Retention::new(),
            images: BTreeMap::new(),
            stale: Vec::new(),
            created: 0,
            parents: BTreeMap::new(),
            reserved: 0,
            owed: Vec::new(),
            cover: None,
        }
    }

    /// `node` as `shapeland_effects::decide` takes it, from the scene
    /// alone: one entry with those of the blurs inside it. A node that
    /// shows nothing has no entry and nor has what is inside; one whose
    /// sigma is too small has only those of what is inside. One that no
    /// image can hold is not within size, nor is one whose sigma asks for
    /// more than [`MOST_REACH`] texels.
    pub fn entries(&self, node: &BlurNode) -> Vec<Entry> {
        let mut plans = Vec::new();
        let reads = Reads::Subtree;
        let i = self.plan(node, None, reads, self.whole(), &|_| true, &mut plans);
        entries_of(&plans, i)
    }

    /// Takes every blur of the scene, back to front, through one frame and
    /// computes what it lacks. `decisions` holds a verdict for each entry
    /// of [`Self::entries`]. The images and the scratch of `on` have `room`
    /// bytes together after the frame, if letting go of what no blur drawn
    /// needs is enough for that: of the scratch first, then of the levels
    /// of blurs that are not drawn. Within the frame more may be held, an
    /// old image beside the new one for as long as the GPU reads it. The
    /// order of the nodes among themselves and
    /// among other content is the caller's, and so is the damage when it
    /// changes.
    ///
    /// After an error nothing that this frame asked for counts as made, and
    /// the next frame's damage covers whatever this one's would have.
    pub fn frame(
        &mut self,
        on: &mut dyn Passes,
        nodes: &[BlurNode],
        decisions: &Decisions,
        room: u64,
    ) -> Result<BlurFrame, String> {
        let verdicts = decisions.nodes.iter();
        let drawn: BTreeSet<NodeId> = verdicts
            .filter(|(_, verdict)| *verdict == Verdict::Drawn)
            .map(|(node, _)| *node)
            .collect();
        let is_drawn = |node: NodeId| drawn.contains(&node);
        let mut plans = Vec::new();
        let top: Vec<usize> = nodes
            .iter()
            .map(|n| self.plan(n, None, Reads::Subtree, self.whole(), &is_drawn, &mut plans))
            .collect();

        let works = self.advance(&mut plans);
        let made = self.make_all(on, &plans, &works, decisions);
        on.end_node();
        // One blur after the other uses the scratch.
        let effects = plans.iter().filter(|p| p.is_drawn());
        let scratch = effects.map(|p| p.scratch()).max().unwrap_or(0);
        let hidden = plans.iter().filter(|p| !p.is_drawn());
        let hidden: Vec<NodeId> = hidden.map(|p| p.node.node).collect();
        let made = made.and_then(|remade| {
            self.make_room(on, scratch, &hidden, room)?;
            Ok(remade)
        });
        let remade = match made {
            Ok(remade) => remade,
            Err(e) => {
                // The records say that the levels are made. The error to tell
                // of is the first.
                let _ = self.drop_kept(on);
                // One rect for all, however many frames fail.
                let owed = self.owed.iter();
                self.owed = vec![owed.fold(PixelRect::EMPTY, |all, r| all.union(*r))];
                return Err(format!("a blur: {e:?}"));
            }
        };

        let made = plans.iter().zip(&works).filter(|(p, _)| p.is_drawn());
        let made = made.map(|(p, work)| (p.node.node, p.made(work)));
        let made = made.collect();
        let damage = std::mem::take(&mut self.owed).into_iter();
        let damage = damage.map(|r| r.intersection(self.whole()));
        Ok(BlurFrame {
            drawn: plans.iter().map(|p| (p.node.node, p.shown())).collect(),
            made,
            damage: damage.filter(|r| !r.is_empty()).map(rect).collect(),
            items: top.iter().map(|i| self.item(&plans, *i)).collect(),
            remade,
        })
    }

    /// From now on `bytes` of scratch are needed by others that are given
    /// the same passes. [`Self::frame`] counts at least so many as held, once
    /// with its own, and lets go of no scratch that they need.
    pub fn reserve_scratch(&mut self, bytes: u64) {
        self.reserved = bytes;
    }

    /// What is held for `node`.
    pub fn held(&self, node: NodeId) -> Held {
        let images = self.images.get(&node).copied().unwrap_or_default();
        Held {
            input: images.input.map(|p| p.image),
            output: images.output.map(|p| p.image),
        }
    }

    /// The bytes of the images held.
    pub fn bytes(&self) -> u64 {
        let images = self.images.values().flat_map(|i| [i.input, i.output]);
        images.flatten().map(|p| p.image.bytes()).sum()
    }

    /// Lets go of one level of `node`; no damage.
    pub fn drop_level(
        &mut self,
        on: &mut dyn Passes,
        node: NodeId,
        level: Level,
    ) -> Result<(), String> {
        self.kept.drop_level(slot(node), level);
        self.release_unused(on).map_err(release_failed)
    }

    /// Lets go of every level of every node. What the last frame showed is
    /// still known, so this alone damages nothing.
    pub fn drop_kept(&mut self, on: &mut dyn Passes) -> Result<(), String> {
        for node in self.parents.keys() {
            self.kept.drop_level(slot(*node), Level::Input);
            self.kept.drop_level(slot(*node), Level::Output);
        }
        self.release_unused(on).map_err(release_failed)
    }

    /// Releases all it holds on the renderer, rasters included.
    pub fn close(mut self, on: &mut dyn Passes) -> Result<(), String> {
        self.drop_kept(on)?;
        match self.cover {
            Some((cover, _)) => on.renderer().release(cover).map_err(release_failed),
            None => Ok(()),
        }
    }

    /// The surface's pixels.
    pub(crate) fn whole(&self) -> PixelRect {
        pixels(Rect::of_surface(self.surface))
    }

    fn is_small(&self, kernel: &Kernel) -> bool {
        kernel.sigma.iter().all(|s| draws_input(*s, &self.limits))
    }

    /// The bounds of all that is in `node`, in pixels from its origin, as if
    /// every blur inside were drawn with its effect: from the scene alone.
    fn bounds(&self, node: &BlurNode) -> PixelRect {
        let blurs = blurs_in(node).filter(|b| b.visible && b.opacity > 0);
        blurs.fold(pixels(node.bounds), |all, blur| {
            let kernel = kernel_of(blur);
            let mut bounds = moved(self.bounds(blur), blur.origin);
            if !self.is_small(&kernel) && is_in_reach(&kernel) && !bounds.is_empty() {
                let [x, y] = kernel.reach().map(|r| r as i32);
                bounds = PixelRect::new(
                    bounds.x0.saturating_sub(x),
                    bounds.y0.saturating_sub(y),
                    bounds.x1.saturating_add(x),
                    bounds.y1.saturating_add(y),
                );
            }
            all.union(bounds.intersection(pixels(blur.clip)))
        })
    }

    /// Adds the plan of `node` and, after it, of all that is inside, and
    /// gives its place in `plans`. What `node` itself `reads` is its subtree
    /// but for a [`crate::Backdrops`]' node. `target` is what is needed of
    /// what the node is drawn into; `is_drawn` says for a node with an entry
    /// whether it is drawn with its effect.
    pub(crate) fn plan<'a>(
        &self,
        node: &'a BlurNode,
        parent: Option<usize>,
        reads: Reads,
        target: PixelRect,
        is_drawn: &dyn Fn(NodeId) -> bool,
        plans: &mut Vec<Plan<'a>>,
    ) -> usize {
        let kernel = kernel_of(node);
        let frame = EffectFrame {
            draw: Draw::Effect,
            reads,
            linear: [node.scale, 0.0, 0.0, node.scale],
            fraction: node.fraction,
            target_scale: 1.0,
            kernel,
            origin: node.origin,
            bounds: moved(self.bounds(node), node.origin),
            clip: pixels(node.clip),
            target,
            opacity: f32::from(node.opacity) / 255.0,
            damage: Vec::new(),
        };
        let regions = frame.regions();
        let open = frame.clip.intersection(target);
        let is_small = self.is_small(&kernel);
        let shown = if is_small {
            frame.bounds.intersection(open)
        } else {
            regions.visible
        };
        let is_seen = node.visible && node.opacity > 0 && !shown.is_empty();
        let mut plan = Plan {
            node,
            parent,
            inside: Vec::new(),
            is_small,
            is_within_size: is_in_reach(&kernel),
            is_seen,
            frame,
            regions,
        };
        for level in [Level::Input, Level::Output] {
            let needed = plan.needed(level);
            let is_held = needed.is_empty() || desc_of(held_over(needed)).validate().is_ok();
            plan.is_within_size &= is_held;
        }
        // One that is not seen has no verdict. Its record takes it as drawn
        // with its effect: if it was, hiding what it is inside changes
        // nothing of it. If it fell back, it counts as changed both when
        // that one is hidden and when it is shown again, and damages it.
        let falls_back = is_seen && !is_drawn(node.node);
        plan.frame.draw = if !node.visible {
            Draw::Nothing
        } else if is_small || !plan.is_within_size || falls_back {
            Draw::Input
        } else {
            Draw::Effect
        };
        let needed_inside = match plan.shown() {
            Draw::Effect => regions.input,
            Draw::Input => open,
            Draw::Nothing => PixelRect::EMPTY,
        };
        let own: Vec<PixelRect> = node.damage.iter().map(|r| pixels(*r)).collect();
        plan.damage(&own);

        let i = plans.len();
        plans.push(plan);
        let target = moved(needed_inside, back(node.origin));
        for blur in blurs_in(node) {
            let inner = self.plan(blur, Some(i), Reads::Subtree, target, is_drawn, plans);
            plans[i].inside.push(inner);
        }
        i
    }

    /// Takes the records through the frame, the innermost blurs first, and
    /// owes the damage: what is to be made for each plan.
    fn advance(&mut self, plans: &mut [Plan]) -> Vec<Work> {
        let id = |i: usize| plans[i].node.node;
        let parents = (0..plans.len()).map(|i| (id(i), plans[i].parent.map(id)));
        let parents: BTreeMap<_, _> = parents.collect();
        let before = std::mem::replace(&mut self.parents, parents);
        for (node, parent) in before {
            if self.parents.get(&node) == Some(&parent) {
                continue;
            }
            // It is gone, or it is inside another one now.
            let area = self.kept.forget(slot(node));
            match parent {
                None => self.owed.push(area),
                Some(parent) => {
                    let mut plans = plans.iter_mut();
                    if let Some(plan) = plans.find(|p| p.node.node == parent) {
                        plan.damage(&[area]);
                    }
                }
            }
        }

        let mut works = vec![Work::default(); plans.len()];
        // Each plan is before those of what is inside.
        for i in (0..plans.len()).rev() {
            let plan = &plans[i];
            let work = self.kept.frame(slot(plan.node.node), &plan.frame);
            match plan.parent {
                None => self.owed.extend(&work.landing),
                Some(parent) => plans[parent].damage(&work.landing),
            }
            works[i] = work;
        }
        works
    }

    /// Carries out all that `works` ask for, the innermost blurs first, and
    /// releases what is no longer kept. Gives what was made for each blur
    /// drawn.
    fn make_all(
        &mut self,
        on: &mut dyn Passes,
        plans: &[Plan],
        works: &[Work],
        decisions: &Decisions,
    ) -> Result<Vec<Remade>, Error> {
        let drawn = plans.iter().filter(|p| p.is_drawn());
        let sizes = drawn.map(|p| size_of(held_over(p.needed(Level::Input))));
        if let Some(size) = sizes.reduce(larger) {
            self.hold_cover(on, size)?;
        }
        let mut remade = Vec::new();
        for (i, work) in works.iter().enumerate().rev() {
            if plans[i].is_drawn() {
                on.start_node(plans[i].node(), false, decisions);
                remade.push(self.make(on, plans, i, work, None)?);
            }
        }
        self.release_unused(on)?;
        Ok(remade)
    }

    /// Lets go of what no blur drawn needs, for all to have `room` bytes:
    /// of scratch over what is `needed`, and of what the `hidden` keep.
    pub(crate) fn make_room(
        &mut self,
        on: &mut dyn Passes,
        needed: u64,
        hidden: &[NodeId],
        room: u64,
    ) -> Result<(), Error> {
        let needed = needed.max(self.reserved);
        let scratch = on.log().scratch_bytes;
        if scratch > needed && self.bytes() + scratch > room {
            on.release_scratch();
        }
        // `trim` counts the regions of what is hidden, so all the rest is
        // taken off, and with it what their images are rounded out by.
        let regions = hidden.iter().map(|node| self.kept.kept(slot(*node)));
        let regions: u64 = regions.map(|kept| kept.bytes()).sum();
        let all = self.bytes() + on.log().scratch_bytes.max(self.reserved);
        self.kept
            .trim(room.saturating_sub(all.saturating_sub(regions)));
        self.release_unused(on)
    }

    /// Holds a cover for the surface and for fragments of up to `size`.
    pub(crate) fn hold_cover(&mut self, on: &mut dyn Passes, size: [u32; 2]) -> Result<(), Error> {
        let size = larger(size, [self.surface.width, self.surface.height]);
        let held = self.cover.map_or([0, 0], |(_, held)| held);
        let size = larger(size, held);
        if size == held {
            return Ok(());
        }
        let [w, h] = size.map(f64::from);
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
        let cover = on.renderer().rasterize(&prepare(&fill)?)?;
        match self.cover.replace((cover, size)) {
            Some((smaller, _)) => on.renderer().release(smaller),
            None => Ok(()),
        }
    }

    /// Makes what the `i`-th plan, a drawn one, lacks: from its content, or
    /// from what is `beneath` it. Gives what that was.
    pub(crate) fn make(
        &mut self,
        on: &mut dyn Passes,
        plans: &[Plan],
        i: usize,
        work: &Work,
        beneath: Option<&Frame>,
    ) -> Result<Remade, Error> {
        let plan = &plans[i];
        let (id, origin, kernel) = (plan.node.node, plan.node.origin, plan.frame.kernel);
        let rendered = work.input.iter().map(|r| moved(*r, back(origin)));
        let rendered: Vec<PixelRect> = rendered.collect();
        let blurred: Vec<PixelRect> = work.output.iter().map(|t| t.0).collect();
        let created = self.created;

        // The input's image is there if it is read, and if it stays kept.
        let mut copies = Vec::new();
        let mut input = None;
        if !blurred.is_empty() || self.kept.kept(slot(id)).input.is_some() {
            let needed = plan.needed(Level::Input);
            input = Some(self.hold(on, id, Level::Input, needed, &rendered, &mut copies)?);
        }
        let needed = plan.needed(Level::Output);
        let output = self.hold(on, id, Level::Output, needed, &blurred, &mut copies)?;
        if !copies.is_empty() {
            on.copy(&copies)?;
        }
        let remade = plan.remade(work, self.created - created);
        let Some(input) = input.filter(|_| !blurred.is_empty()) else {
            return Ok(remade);
        };

        let corner = |p: &Placed| [p.over.x0, p.over.y0];
        if !rendered.is_empty() {
            let [width, height] = input.image.size;
            let size = SurfaceSize::new(width, height);
            let at = back(corner(&input));
            let mut frame = match beneath {
                // It is placed on the surface, and the input from the origin.
                Some(beneath) => moved_frame(beneath, [0, 1].map(|i| at[i] - origin[i]), size),
                None => Frame::new(size, Color::TRANSPARENT),
            };
            let place = Place {
                at,
                clip: pixels(Rect::of_surface(size)),
                group: 0,
            };
            // Nothing for a backdrop.
            for item in self.content(plans, i) {
                item.push(place, &mut frame);
            }
            frame.damage = rendered.iter().map(|r| rect(moved(*r, at))).collect();
            on.render_fragment(&frame, input.image.image)?;
        }
        on.blur(&BlurJob {
            input: input.image.image,
            // Whole texels: the image starts at a multiple of them.
            input_at: corner(&input).map(|v| v >> kernel.level),
            output: output.image.image,
            output_at: corner(&output),
            kernel,
            texels: work.output.clone(),
        })?;
        Ok(remade)
    }

    /// The image of one level, which holds `needed`: the one held if it is
    /// the right one, else a new one. `copies` then gets what is still good
    /// in the old one, all but `made`, which the frame makes.
    fn hold(
        &mut self,
        on: &mut dyn Passes,
        node: NodeId,
        level: Level,
        needed: PixelRect,
        made: &[PixelRect],
        copies: &mut Vec<CopyJob>,
    ) -> Result<Placed, Error> {
        let images = self.images.entry(node).or_default();
        let held = match level {
            Level::Input => &mut images.input,
            Level::Output => &mut images.output,
        };
        let over = held_over(needed);
        if let Some(held) = *held
            && held.over == over
        {
            return Ok(held);
        }
        let desc = desc_of(over);
        let image = HeldImage {
            image: on.renderer().create_image(desc)?,
            size: [desc.width, desc.height],
        };
        self.created += image.bytes();
        let new = Placed { image, over };
        if let Some(old) = held.replace(new) {
            self.stale.push(old.image.image);
            let mut good = Region::of(needed.intersection(old.over));
            made.iter().for_each(|r| good.remove(*r));
            copies.extend(good.rects().iter().map(|r| {
                let source = moved(*r, [-old.over.x0, -old.over.y0]);
                let [u0, v0, u1, v1] = [source.x0, source.y0, source.x1, source.y1];
                CopyJob {
                    from: old.image.image,
                    source: TexelRect::new(u0 as u32, v0 as u32, u1 as u32, v1 as u32),
                    to: image.image,
                    at: [r.x0 - over.x0, r.y0 - over.y0].map(|v| v as u32),
                }
            }));
        }
        Ok(new)
    }

    /// Releases the images of levels that are no longer kept.
    pub(crate) fn release_unused(&mut self, on: &mut dyn Passes) -> Result<(), Error> {
        for (node, images) in &mut self.images {
            let kept = self.kept.kept(slot(*node));
            let input = images.input.take_if(|_| kept.input.is_none());
            let output = images.output.take_if(|_| kept.output.is_none());
            let unused = [input, output].into_iter().flatten();
            self.stale.extend(unused.map(|p| p.image.image));
        }
        self.images
            .retain(|_, images| images.input.is_some() || images.output.is_some());
        while let Some(image) = self.stale.pop() {
            on.release_image(image)?;
        }
        Ok(())
    }

    /// What the `i`-th plan is drawn as, once its levels and those of what
    /// is inside are made; `None` if nothing of it is seen.
    fn item(&self, plans: &[Plan], i: usize) -> Option<Item> {
        let plan = &plans[i];
        let BlurNode {
            origin, opacity, ..
        } = *plan.node;
        if !plan.is_seen {
            return None;
        }
        if !plan.is_drawn() {
            return Some(Item::Input {
                origin,
                opacity,
                clip: plan.frame.clip,
                content: self.content(plans, i),
            });
        }
        self.output(plan, opacity)
    }

    /// The output of a drawn plan, once it is made.
    pub(crate) fn output(&self, plan: &Plan, opacity: u8) -> Option<Item> {
        let output = self.images.get(&plan.node.node)?.output?;
        let origin = plan.node.origin;
        let level = plan.frame.kernel.level;
        Some(Item::Output {
            image: output.image,
            at: [
                origin[0] + (output.over.x0 << level),
                origin[1] + (output.over.y0 << level),
            ],
            // At most MAX_PAINT_ENLARGEMENT.
            level: level as u8,
            opacity,
            clip: plan.regions.visible,
            cover: self.cover?.0,
        })
    }

    /// What is in the `i`-th plan's node, back to front.
    fn content(&self, plans: &[Plan], i: usize) -> Vec<Item> {
        let mut inside = plans[i].inside.iter();
        let item = |content: &Content| match content {
            Content::Instance(instance) => Some(Item::Instance(*instance)),
            Content::Blur(_) => self.item(plans, *inside.next()?),
        };
        plans[i].node.content.iter().filter_map(item).collect()
    }
}

/// Whether a raster at `offset`, an instance's or a group clip's, is past
/// the renderer's limit on offsets. It then covers no pixel of the frame,
/// whatever its clip says, and is to be left out: the renderer refuses the
/// whole frame for one such offset (R7), and an effect would lose its input.
///
/// Offsets within the limit where they were given can pass it here, since
/// an effect's input has its corner elsewhere: a list scrolled by a million
/// pixels has such rows, with a clip that does not tell where they are.
///
/// Leaving them out changes no pixel, so nothing has to fall back, and
/// `decide` need not know. The offset is looked at and not the raster's
/// bounds, which nothing here knows; the assertion below says why it is
/// enough.
fn is_far_off(offset: [i32; 2]) -> bool {
    let limit = MAX_INSTANCE_OFFSET.unsigned_abs();
    offset.iter().any(|v| v.unsigned_abs() > limit)
}

// A raster has nothing further than 32,768 pixels from its own origin, and no
// frame, of a surface or of an image, is larger than 8,192: a raster that
// reaches into one from either side has an offset far below 2^20. Limits
// for which this did not hold would make `is_far_off` drop what is seen.
const _: () = assert!(
    MAX_PREPARED_COORDINATE / SUBPIXELS_PER_PIXEL + (MAX_SURFACE_DIMENSION as i32)
        < MAX_INSTANCE_OFFSET
);

/// `paint`, of which only what is in `clip` is seen, with an origin that the
/// renderer takes.
///
/// Unlike a raster, an image may reach the frame from an origin past the
/// limit: enlarged by 256 it is up to 2^21 pixels wide. Left out it would be
/// missed, so the texels before `clip` are taken off its source instead and
/// the origin moves up by as many. One texel before the first pixel's own
/// stays, because a pixel also reads the texel beside its own (R50), and at
/// the source's edge it would read the same one twice.
///
/// An origin past the limit on the other side has no pixel in the frame, so
/// `clip` is empty and there is no call. An origin within the limit is left
/// as it is.
fn with_near_origin(paint: Paint, clip: PixelRect) -> Paint {
    let before = |origin: i32, first: i32| {
        if origin >= -MAX_PAINT_ORIGIN {
            return 0;
        }
        // Not negative: the first pixel seen is in the image.
        ((first.saturating_sub(origin) >> paint.m) - 1).max(0)
    };
    let [u, v] = [before(paint.ax, clip.x0), before(paint.ay, clip.y0)];
    Paint {
        source: TexelRect {
            u0: paint.source.u0 + u as u32,
            v0: paint.source.v0 + v as u32,
            ..paint.source
        },
        ax: paint.ax + (u << paint.m),
        ay: paint.ay + (v << paint.m),
        ..paint
    }
}

/// `of` moved by `at` into a frame of `size`, without the instances that
/// cannot reach it, so that the renderer takes it if it took `of`.
fn moved_frame(of: &Frame, at: [i32; 2], size: SurfaceSize) -> Frame {
    let by = |x: i32, y: i32| [x.saturating_add(at[0]), y.saturating_add(at[1])];
    let mut frame = Frame::new(size, of.background);
    // Whether a group shows nothing because its clip, or that of a group it
    // is in, is far off: by the group's number, 0 for the root. A parent's
    // number is the lower one.
    let mut is_gone = vec![false];
    for group in &of.groups {
        let clip = group.clip.map(|clip| {
            let [dx, dy] = by(clip.dx, clip.dy);
            GroupClip { dx, dy, ..clip }
        });
        let near = clip.filter(|clip| !is_far_off([clip.dx, clip.dy]));
        let in_gone = is_gone.get(group.parent as usize) == Some(&true);
        is_gone.push(in_gone || near != clip);
        // One that is gone stays, or the numbers of those after it would
        // change. It has no clip then, which would show all that is in it,
        // but its instances are left out below, and a group without any has
        // no effect (R15).
        frame.groups.push(Group {
            clip: near,
            ..*group
        });
    }
    let whole = pixels(Rect::of_surface(size));
    let mut paints = of.paints.iter().peekable();
    for (i, instance) in of.instances.iter().enumerate() {
        let mut clip = moved(pixels(instance.clip), at).intersection(whole);
        let paint = paints.next_if(|paint| paint.instance as usize == i);
        let paint = paint.map(|paint| {
            let [ax, ay] = by(paint.ax, paint.ay);
            let TexelRect { u0, v0, u1, v1 } = paint.source;
            let [w, h] = [u1 - u0, v1 - v0].map(|v| (v << paint.m) as i32);
            let lands = PixelRect::new(ax, ay, ax.saturating_add(w), ay.saturating_add(h));
            clip = clip.intersection(lands);
            Paint {
                instance: frame.instances.len() as u32,
                ax,
                ay,
                ..*paint
            }
        });
        let [dx, dy] = by(instance.dx, instance.dy);
        let in_gone = is_gone.get(instance.group as usize) == Some(&true);
        if clip.is_empty() || is_far_off([dx, dy]) || in_gone {
            continue;
        }
        frame
            .paints
            .extend(paint.map(|paint| with_near_origin(paint, clip)));
        frame.instances.push(Instance {
            dx,
            dy,
            clip: rect(clip),
            ..*instance
        });
    }
    frame
}

/// The entries of the `i`-th plan.
pub(crate) fn entries_of(plans: &[Plan], i: usize) -> Vec<Entry> {
    let plan = &plans[i];
    if !plan.is_seen {
        return Vec::new();
    }
    let inside = plan.inside.iter().flat_map(|i| entries_of(plans, *i));
    let inside: Vec<Entry> = inside.collect();
    if plan.is_small {
        return inside;
    }
    vec![Entry::Effect(EffectEntry {
        node: plan.node.node,
        backdrop: matches!(plan.frame.reads, Reads::Backdrop(_)),
        // A node here has a uniform scale and no other transform.
        honoured: true,
        within_size: plan.is_within_size,
        charge: blur_charge(&plan.regions, plan.frame.kernel.level),
        inside,
    })]
}

/// The blurs directly inside `node`.
fn blurs_in(node: &BlurNode) -> impl Iterator<Item = &BlurNode> {
    node.content.iter().filter_map(|content| match content {
        Content::Blur(blur) => Some(blur),
        Content::Instance(_) => None,
    })
}

/// The kernel of `node`, whether or not it can be drawn: its output can be
/// enlarged by a paint.
fn kernel_of(node: &BlurNode) -> Kernel {
    let sigma = node.sigma.map(|s| s * node.scale);
    let level = working_level(sigma[0].min(sigma[1]));
    Kernel {
        sigma,
        level: level.min(MAX_PAINT_ENLARGEMENT.into()),
    }
}

/// Whether the passes can blur by `kernel`.
fn is_in_reach(kernel: &Kernel) -> bool {
    let is_finite = kernel.sigma.iter().all(|s| s.is_finite());
    is_finite && kernel.reach_texels().iter().all(|r| *r <= MOST_REACH)
}

/// What a level's image holds where `needed` is needed: that rounded out to
/// multiples of 16. (A multiple of a larger texel is one of 16 pixels.)
fn held_over(needed: PixelRect) -> PixelRect {
    let down = |v: i32| v.div_euclid(16) * 16;
    let up = |v: i32| down(v.saturating_add(15));
    let PixelRect { x0, y0, x1, y1 } = needed;
    PixelRect::new(down(x0), down(y0), up(x1), up(y1))
}

/// The image that holds `over`.
fn desc_of(over: PixelRect) -> ImageDesc {
    let [width, height] = size_of(over);
    ImageDesc {
        width,
        height,
        kind: ImageKind::Color,
    }
}

fn size_of(r: PixelRect) -> [u32; 2] {
    // At most 2^32 - 1 apart.
    [r.width(), r.height()].map(|v| v as u32)
}

fn larger(a: [u32; 2], b: [u32; 2]) -> [u32; 2] {
    [a[0].max(b[0]), a[1].max(b[1])]
}

pub(crate) fn slot(node: NodeId) -> Slot {
    Slot {
        effect: node,
        surface: Surface::Display(0),
    }
}

pub(crate) fn release_failed(e: Error) -> String {
    format!("release what a blur holds: {e:?}")
}

fn back([x, y]: [i32; 2]) -> [i32; 2] {
    [x.saturating_neg(), y.saturating_neg()]
}

fn moved(r: PixelRect, [x, y]: [i32; 2]) -> PixelRect {
    PixelRect::new(
        r.x0.saturating_add(x),
        r.y0.saturating_add(y),
        r.x1.saturating_add(x),
        r.y1.saturating_add(y),
    )
}

pub(crate) fn pixels(r: Rect) -> PixelRect {
    PixelRect::new(r.x0, r.y0, r.x1, r.y1)
}

pub(crate) fn rect(r: PixelRect) -> Rect {
    Rect::new(r.x0, r.y0, r.x1, r.y1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use spinext_core::{Renderer, Target, TileSize};
    use spinext_cpu::CpuRenderer;

    /// A frame moved has the same pixels elsewhere: instances, a group's
    /// clip and an enlarged image, each at a place of its own. What lands
    /// outside is left out, and the paints stay with their instances.
    ///
    /// Catches: a group's clip or a paint that stays where it was; a paint
    /// on the instance that took the place of one left out.
    #[test]
    fn a_moved_frame_has_the_same_pixels() {
        let mut r = CpuRenderer::new();
        // A triangle, so that a clip has pixels covered in part.
        let mut path = Path::new();
        path.move_to(0.0, 0.0).line_to(40.0, 0.0).line_to(0.0, 30.0);
        path.close();
        let fill = Fill {
            path,
            rule: FillRule::NonZero,
            transform: Transform::IDENTITY,
        };
        let raster = r.rasterize(&prepare(&fill).unwrap()).unwrap();
        let desc = ImageDesc {
            width: 8,
            height: 8,
            kind: ImageKind::Color,
        };
        let image = r.create_image(desc).unwrap();
        let texels = TexelRect::new(0, 0, 8, 8);
        let shades = (0..64u8).flat_map(|i| [3 * i, 255 - 3 * i, i, 255]);
        let shades: Vec<u8> = shades.collect();
        r.write_image(image, texels, &shades).unwrap();

        let all = Rect::new(-500, -500, 500, 500);
        let instance = |[dx, dy]: [i32; 2], clip, group| Instance {
            raster,
            dx,
            dy,
            color: Color::new(40, 90, 10, 200),
            opacity: 220,
            clip,
            group,
        };
        let paint = |instance, ax, ay| Paint {
            instance,
            image,
            source: texels,
            ax,
            ay,
            m: 2,
            opaque: false,
        };
        let mut frame = Frame::new(SurfaceSize::new(120, 90), Color::new(9, 60, 120, 255));
        frame.groups.push(Group {
            parent: 0,
            opacity: 180,
            clip: Some(GroupClip {
                raster,
                dx: 44,
                dy: 32,
            }),
        });
        frame.instances = vec![
            // Two outside of the part, one by its clip and one by its paint.
            instance([0, 0], Rect::new(0, 0, 20, 20), 0),
            instance([0, 0], all, 0),
            instance([30, 22], all, 0),
            instance([48, 30], all, 0),
            instance([40, 28], all, 1),
        ];
        frame.paints = vec![paint(1, -20, -20), paint(3, 50, 34), paint(4, 46, 36)];

        let (at, size) = ([-32, -24], SurfaceSize::new(48, 40));
        let part = moved_frame(&frame, at, size);
        assert_eq!((part.instances.len(), part.paints.len()), (3, 2));
        let mut render = |frame: &Frame| {
            let mut target = Target::new(frame.size);
            r.render(frame, TileSize::T16, &mut target).unwrap();
            target
        };
        let (whole, part) = (render(&frame), render(&part));
        for (x, y) in (0..size.height).flat_map(|y| (0..size.width).map(move |x| (x, y))) {
            let there = whole.pixel(x + 32, y + 24);
            assert_eq!(part.pixel(x, y), there, "pixel ({x}, {y})");
        }
    }

    /// Offsets past the limit once the frame is moved, by one pixel and by
    /// many: a raster and a group's clip are left out, with all that is in
    /// the group and in a group inside it, and an image that reaches the
    /// part from there is drawn. The renderer takes the part, and its pixels
    /// are those of the whole.
    ///
    /// Catches: an offset or a paint's origin not looked at; a group shown
    /// without its clip; an inner group shown; the numbers of the groups
    /// after it changed; an image left out for its origin; its source cut by
    /// a texel too many or its origin moved by another number.
    #[test]
    fn a_moved_frame_is_within_the_limits() {
        let mut r = CpuRenderer::new();
        let mut path = Path::new();
        path.move_to(0.0, 0.0).line_to(120.0, 0.0);
        path.line_to(120.0, 90.0).line_to(0.0, 90.0).close();
        let fill = Fill {
            path,
            rule: FillRule::NonZero,
            transform: Transform::IDENTITY,
        };
        let raster = r.rasterize(&prepare(&fill).unwrap()).unwrap();
        // At m = 8 it is 1,049,600 pixels wide, 1,024 more than the limit.
        let [width, height] = [4100, 4];
        let desc = ImageDesc {
            width,
            height,
            kind: ImageKind::Color,
        };
        let image = r.create_image(desc).unwrap();
        // No texel is like the one beside it.
        let shade = |i: u32| [(i * 37 % 251) as u8, (i * 101 % 241) as u8, 90, 255];
        let shades: Vec<u8> = (0..width * height).flat_map(shade).collect();
        let source = TexelRect::new(0, 0, width, height);
        r.write_image(image, source, &shades).unwrap();

        let limit = MAX_INSTANCE_OFFSET;
        let all = Rect::new(-limit, -limit, limit, limit);
        let at = |dx, group| Instance {
            raster,
            dx,
            dy: 0,
            color: Color::new(40, 90, 10, 200),
            opacity: 220,
            clip: all,
            group,
        };
        let group = |parent, dx: Option<i32>| Group {
            parent,
            opacity: 200,
            clip: dx.map(|dx| GroupClip { raster, dx, dy: 0 }),
        };
        let size = SurfaceSize::new(120, 90);
        let mut frame = Frame::new(size, Color::new(9, 60, 120, 255));
        frame.groups = vec![
            group(0, Some(-limit)),
            group(1, None),
            group(0, Some(70)),
            group(0, Some(-limit + 40)),
        ];
        frame.instances = vec![
            at(-limit, 0),
            // The image, on the root.
            at(0, 0),
            // In the group whose clip is gone, and one group further in.
            at(0, 1),
            at(0, 2),
            // In the group after them.
            at(0, 3),
            // At the limit once it is moved, and in a clip that is.
            at(-limit + 40, 0),
            at(0, 4),
            at(limit, 0),
        ];
        frame.paints = vec![Paint {
            instance: 1,
            image,
            source,
            ax: -limit,
            ay: 0,
            m: 8,
            opaque: false,
        }];

        let (by, size) = ([-40, -24], SurfaceSize::new(64, 48));
        let part = moved_frame(&frame, by, size);
        let offsets: Vec<i32> = part.instances.iter().map(|i| i.dx).collect();
        assert_eq!(offsets, [-40, -40, -limit, -40, limit - 40]);
        assert_eq!(part.groups.len(), 4);
        assert!(part.paints[0].source.u0 > 4000, "{:?}", part.paints);
        let mut render = |frame: &Frame| {
            let mut target = Target::new(frame.size);
            r.render(frame, TileSize::T16, &mut target).unwrap();
            target
        };
        let (whole, part) = (render(&frame), render(&part));
        for (x, y) in (0..size.height).flat_map(|y| (0..size.width).map(move |x| (x, y))) {
            let there = whole.pixel(x + 40, y + 24);
            assert_eq!(part.pixel(x, y), there, "pixel ({x}, {y})");
        }
    }
}
