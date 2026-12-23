// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A small world that shows a stale pixel: an effect, maybe one inside it,
//! and a display, all holding 64-bit values in place of colours.
//!
//! Every value is a hash of all it was made from, so a kept value is right
//! only if it was made from exactly what this frame would read. A
//! [`Policy`] says what to compute; [`World::step`] computes that and
//! nothing else, then draws the damage, and compares the display with the
//! same frame made from nothing.
//!
//! [`Model`] is a policy that keeps sets of valid cells: slow, plain, and
//! able to break one rule at a time ([`Naive`]), so that a sequence can be
//! shown to be stale without the rule it tests. Neither calls the crate's
//! rules: only its plain types are used.

use std::collections::{BTreeSet, HashMap, HashSet};

use shapeland_damage::PixelRect;
use shapeland_effects::{
    Backdrop, Draw, EffectFrame, Kernel, Level, NodeId, Reads, Regions, Slot, Surface, TexelRect,
};

use super::{Cell, cells, cells_of, has, hash, moved, rect};

/// The value of a cell that was never made.
const UNMADE: u64 = 0xdead;

/// What a policy asks of a frame, as cells: the input and the landing in
/// the target's pixels, the output in texels.
#[derive(Default)]
pub struct Step {
    pub input: BTreeSet<Cell>,
    pub output: BTreeSet<Cell>,
    pub landing: BTreeSet<Cell>,
}

/// Says what a frame computes for an effect.
pub trait Policy {
    fn regions(&self, frame: &EffectFrame) -> Regions;
    fn frame(&mut self, slot: Slot, frame: &EffectFrame) -> Step;
    fn drop_level(&mut self, slot: Slot, level: Level);
    /// Whether a pixel of the input, from the effect's origin, and a texel
    /// of the output are held.
    fn holds(&self, slot: Slot, level: Level, cell: Cell) -> bool;
}

// The geometry, written apart from the crate's.

fn reach(sigma: f64) -> i32 {
    (3.0 * sigma).ceil() as i32
}

fn texels(pixels: i32, level: u32) -> i32 {
    (pixels + (1 << level) - 1) >> level
}

/// The visible output if the target needed all of itself.
fn shown(f: &EffectFrame) -> PixelRect {
    let b = f.bounds;
    if b.is_empty() {
        return PixelRect::EMPTY;
    }
    let by = match f.reads {
        Reads::Subtree => f.kernel.sigma.map(reach),
        Reads::Backdrop(_) => [0; 2],
    };
    rect(b.x0 - by[0], b.y0 - by[1], b.x1 + by[0], b.y1 + by[1]).intersection(f.clip)
}

/// The texels a rect from the origin touches, grown.
fn touched(r: PixelRect, level: u32, by: [i32; 2]) -> PixelRect {
    if r.is_empty() {
        return PixelRect::EMPTY;
    }
    rect(
        (r.x0 >> level) - by[0],
        (r.y0 >> level) - by[1],
        texels(r.x1, level) + by[0],
        texels(r.y1, level) + by[1],
    )
}

fn covered(t: PixelRect, level: u32) -> PixelRect {
    let n = 1 << level;
    rect(t.x0 * n, t.y0 * n, t.x1 * n, t.y1 * n)
}

fn reach_texels(k: &Kernel) -> [i32; 2] {
    k.sigma.map(|s| texels(reach(s), k.level))
}

fn back(origin: [i32; 2]) -> [i32; 2] {
    [-origin[0], -origin[1]]
}

fn plain_regions(f: &EffectFrame) -> Regions {
    let visible = shown(f).intersection(f.target);
    let from_origin = moved(visible, back(f.origin));
    let output = touched(from_origin, f.kernel.level, [1, 1]);
    let input = touched(output, 0, reach_texels(&f.kernel));
    Regions {
        visible,
        output: TexelRect(output),
        input: moved(covered(input, f.kernel.level), f.origin),
    }
}

/// The texels (first, last) a pixel is drawn from on one axis.
fn drawn_from(pixel: i32, level: u32) -> (i32, i32) {
    if level == 0 {
        return (pixel, pixel);
    }
    // ⌊(pixel + 1/2) / n - 1/2⌋, never a whole number before the floor.
    let first = (2 * pixel + 1 - (1 << level)).div_euclid(2 << level);
    (first, first + 1)
}

// The model policy.

/// The one rule of section 4 that a naive policy lacks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Naive {
    /// None: the model is right.
    No,
    /// Damage to the output is grown with the parameters of the frame it
    /// arrives in, not those the output was made with.
    GrowsWithCurrent,
    /// Damage is not recorded while the effect is not drawn.
    DeafUndrawn,
    /// The output learns of damage from the input, when drawn next.
    OutputLearnsFromInput,
    /// Starting or ceasing to be drawn damages nothing where it lands.
    SilentToggle,
    /// A backdrop's levels are keyed as a subtree's.
    BackdropAsSubtree,
}

/// What both levels are keyed by.
#[derive(Clone, PartialEq)]
struct Key {
    linear: [f64; 4],
    fraction: [f64; 2],
    target_scale: f64,
    reads: Option<(Backdrop, [i32; 2])>,
}

#[derive(Default)]
struct Kept {
    input: Option<(Key, HashSet<Cell>, Vec<PixelRect>)>,
    output: Option<(Key, Kernel, HashSet<Cell>)>,
    before: Option<EffectFrame>,
}

pub struct Model {
    naive: Naive,
    slots: HashMap<Slot, Kept>,
}

impl Model {
    pub fn new(naive: Naive) -> Self {
        Self {
            naive,
            slots: HashMap::new(),
        }
    }

    fn key(&self, f: &EffectFrame) -> Key {
        Key {
            linear: f.linear,
            fraction: f.fraction,
            target_scale: f.target_scale,
            reads: match &f.reads {
                Reads::Backdrop(b) if self.naive != Naive::BackdropAsSubtree => {
                    Some((b.clone(), f.origin))
                }
                _ => None,
            },
        }
    }

    /// Section 5's table.
    fn landing(&self, before: Option<&EffectFrame>, f: &EffectFrame, same: bool) -> BTreeSet<Cell> {
        let on_target = |f: &EffectFrame| match f.draw {
            Draw::Effect => shown(f),
            Draw::Input => f.bounds.intersection(f.clip),
            Draw::Nothing => PixelRect::EMPTY,
        };
        let toggled = before.is_none_or(|b| b.draw != f.draw);
        let still = before.is_some_and(|b| {
            same && b.opacity == f.opacity
                && b.origin == f.origin
                && b.bounds == f.bounds
                && b.clip == f.clip
                && (b.kernel == f.kernel || f.draw != Draw::Effect)
        });
        let whole = match self.naive {
            Naive::SilentToggle => before.is_some() && !still,
            _ => toggled || !still,
        };
        if whole {
            return cells_of(before.map(on_target).into_iter().chain([on_target(f)]));
        }
        let level = f.kernel.level;
        cells_of(f.damage.iter().map(|d| match f.draw {
            Draw::Effect if !d.is_empty() => {
                let t = touched(moved(*d, back(f.origin)), level, reach_texels(&f.kernel));
                let half = (1 << level) / 2;
                let p = moved(covered(t, level), f.origin);
                rect(p.x0 - half, p.y0 - half, p.x1 + half, p.y1 + half).intersection(on_target(f))
            }
            _ => d.intersection(on_target(f)),
        }))
    }
}

/// Takes the texels that change for `d`, damage from the origin, out of
/// `valid`, for an output made with `made`, grown by the reach of `by`.
fn invalidate(valid: &mut HashSet<Cell>, d: PixelRect, made: &Kernel, by: &Kernel) {
    let grown = by.sigma.map(|s| texels(reach(s), made.level));
    let t = touched(d, made.level, grown);
    valid.retain(|c| !has(t, *c));
}

impl Policy for Model {
    fn regions(&self, frame: &EffectFrame) -> Regions {
        plain_regions(frame)
    }

    fn frame(&mut self, slot: Slot, f: &EffectFrame) -> Step {
        let mut kept = self.slots.remove(&slot).unwrap_or_default();
        let naive = self.naive;
        let key = self.key(f);
        let r = plain_regions(f);
        let drawn = f.draw == Draw::Effect && f.opacity > 0.0 && !r.visible.is_empty();
        // Damage is laid out in this frame's grid: a level made in another
        // cannot take it.
        kept.input = kept.input.filter(|k| k.0 == key);
        kept.output = kept.output.filter(|k| k.0 == key);

        if drawn || naive != Naive::DeafUndrawn {
            for d in &f.damage {
                let d = moved(*d, back(f.origin));
                if let Some((_, valid, pending)) = &mut kept.input {
                    valid.retain(|c| !has(d, *c));
                    pending.push(d);
                }
                if let Some((_, made, valid)) = &mut kept.output {
                    match naive {
                        Naive::OutputLearnsFromInput => {}
                        Naive::GrowsWithCurrent => invalidate(valid, d, made, &f.kernel),
                        _ => {
                            let own = *made;
                            invalidate(valid, d, &own, &own);
                        }
                    }
                }
            }
        }

        let mut step = Step::default();
        if drawn {
            if naive == Naive::OutputLearnsFromInput
                && let (Some((_, _, pending)), Some((_, made, valid))) =
                    (&kept.input, &mut kept.output)
            {
                let own = *made;
                for d in pending {
                    invalidate(valid, *d, &own, &own);
                }
            }
            kept.output = kept.output.filter(|k| k.1 == f.kernel);
            let input = moved(r.input, back(f.origin));
            let (_, pixels, pending) =
                kept.input
                    .get_or_insert((key.clone(), HashSet::new(), Vec::new()));
            let (_, _, texels) = kept
                .output
                .get_or_insert((key.clone(), f.kernel, HashSet::new()));
            pending.clear();
            step.output = cells(r.output.0).filter(|c| !texels.contains(c)).collect();
            // Of the input, what the missing texels read.
            let by = reach_texels(&f.kernel);
            let wide: HashSet<Cell> = (step.output.iter())
                .flat_map(|t| (t.0 - by[0]..=t.0 + by[0]).map(|x| (x, t.1)))
                .collect();
            let all: HashSet<Cell> = (wide.iter())
                .flat_map(|t| (t.1 - by[1]..=t.1 + by[1]).map(|y| (t.0, y)))
                .collect();
            let mut read: HashSet<Cell> = (all.iter())
                .flat_map(|t| cells(covered(rect(t.0, t.1, t.0 + 1, t.1 + 1), f.kernel.level)))
                .collect();
            read.retain(|c| !pixels.contains(c));
            step.input = read
                .iter()
                .map(|c| (c.0 + f.origin[0], c.1 + f.origin[1]))
                .collect();
            pixels.extend(read);
            texels.extend(step.output.iter().copied());
            pixels.retain(|c| has(input, *c));
            texels.retain(|c| has(r.output.0, *c));
        }

        let same = kept.before.as_ref().is_some_and(|b| self.key(b) == key);
        step.landing = self.landing(kept.before.as_ref(), f, same);
        kept.before = Some(EffectFrame {
            damage: Vec::new(),
            ..f.clone()
        });
        self.slots.insert(slot, kept);
        step
    }

    fn drop_level(&mut self, slot: Slot, level: Level) {
        if let Some(kept) = self.slots.get_mut(&slot) {
            match level {
                Level::Input => kept.input = None,
                Level::Output => kept.output = None,
            }
        }
    }

    fn holds(&self, slot: Slot, level: Level, cell: Cell) -> bool {
        self.slots.get(&slot).is_some_and(|k| match level {
            Level::Input => k.input.as_ref().is_some_and(|k| k.1.contains(&cell)),
            Level::Output => k.output.as_ref().is_some_and(|k| k.2.contains(&cell)),
        })
    }
}

// The world.

/// An item beneath a backdrop, on the display.
#[derive(Clone, Copy)]
pub struct Item {
    pub node: NodeId,
    pub at: PixelRect,
    pub colour: u64,
}

/// What an effect reads, in the world.
pub enum Source {
    /// Its subtree: a value a pixel, from the origin.
    Subtree(HashMap<Cell, u64>),
    /// What is beneath it, back to front, from `root` on.
    Beneath { items: Vec<Item>, root: usize },
}

/// An effect of the world.
pub struct Layer {
    slot: Slot,
    /// All but `target` and `damage`, which a step fills in. `origin`,
    /// `bounds` and `clip` are on the display, or for an inner effect on
    /// the outer one's grid; `bounds` moves with `origin`.
    pub frame: EffectFrame,
    pub source: Source,
    /// Edits since the last step, from the origin (a backdrop's: on the
    /// display).
    edits: Vec<PixelRect>,
    pixels: HashMap<Cell, u64>,
    texels: HashMap<Cell, u64>,
}

impl Layer {
    fn new(node: u64, frame: EffectFrame, source: Source) -> Self {
        Self {
            slot: Slot {
                effect: NodeId(node),
                surface: Surface::Display(0),
            },
            frame,
            source,
            edits: Vec::new(),
            pixels: HashMap::new(),
            texels: HashMap::new(),
        }
    }

    pub fn slot(&self) -> Slot {
        self.slot
    }

    /// Gives the pixels of `at`, from the origin, new values.
    pub fn edit(&mut self, at: PixelRect, seed: u64) {
        let own = moved(self.frame.bounds, back(self.frame.origin));
        let at = at.intersection(own);
        match &mut self.source {
            Source::Subtree(values) => {
                values.extend(cells(at).map(|c| (c, hash(seed, place(c)))));
            }
            Source::Beneath { .. } => panic!("edit an item instead"),
        }
        self.edits.push(at);
    }

    /// Gives an item beneath a backdrop a new colour.
    pub fn recolour(&mut self, index: usize, colour: u64) {
        let Source::Beneath { items, .. } = &mut self.source else {
            panic!("not a backdrop");
        };
        items[index].colour = colour;
        self.edits.push(items[index].at);
    }

    /// Moves an item beneath a backdrop.
    pub fn move_item(&mut self, index: usize, by: [i32; 2]) {
        let Source::Beneath { items, .. } = &mut self.source else {
            panic!("not a backdrop");
        };
        let old = items[index].at;
        items[index].at = moved(old, by);
        self.edits.extend([old, items[index].at]);
    }

    pub fn move_by(&mut self, by: [i32; 2]) {
        let f = &mut self.frame;
        f.origin = [f.origin[0] + by[0], f.origin[1] + by[1]];
        f.bounds = moved(f.bounds, by);
    }

    /// The frame, with what a backdrop reads taken from the world.
    fn frame_with(&self, target: PixelRect, damage: Vec<PixelRect>) -> EffectFrame {
        let mut f = self.frame.clone();
        if let (Source::Beneath { items, root }, Reads::Backdrop(b)) = (&self.source, &mut f.reads)
        {
            b.beneath = items[*root..].iter().map(|i| i.node).collect();
        }
        f.target = target;
        f.damage = damage;
        f
    }

    /// The value of a pixel of the input, from the origin.
    fn read(&self, c: Cell, inner: Option<&Self>) -> u64 {
        let f = &self.frame;
        let at = (c.0 + f.origin[0], c.1 + f.origin[1]);
        let key = f.linear.iter().chain(&f.fraction).chain([&f.target_scale]);
        let key = key.fold(1, |h, v| hash(h, v.to_bits()));
        match &self.source {
            Source::Subtree(values) => {
                let own = match values.get(&c) {
                    Some(v) if has(f.bounds, at) => hash(key, *v),
                    _ => 0,
                };
                inner.map_or(own, |i| hash(own, i.draws(c, None)))
            }
            Source::Beneath { items, root } => items[*root..]
                .iter()
                .filter(|i| has(i.at, at))
                .fold(key, |h, i| hash(hash(h, i.node.0), i.colour)),
        }
    }

    /// The values of texels of the output, from the kept input: each a hash
    /// of every pixel it reads, texel by texel, along x and then along y.
    fn blur(&self, texels: &BTreeSet<Cell>) -> Vec<(Cell, u64)> {
        let k = &self.frame.kernel;
        let by = reach_texels(k);
        let mut key = hash(k.sigma[0].to_bits(), k.sigma[1].to_bits());
        if let Reads::Backdrop(b) = &self.frame.reads {
            key = hash(key, hash(b.clip.0, b.clip.1));
        }
        let mut halved: HashMap<Cell, u64> = HashMap::new();
        let mut rows: HashMap<Cell, u64> = HashMap::new();
        let mut one = |t: Cell| {
            *halved.entry(t).or_insert_with(|| {
                cells(covered(rect(t.0, t.1, t.0 + 1, t.1 + 1), k.level)).fold(0, |h, c| {
                    hash(h, self.pixels.get(&c).copied().unwrap_or(UNMADE))
                })
            })
        };
        let mut row = |t: Cell| {
            *rows.entry(t).or_insert_with(|| {
                (t.0 - by[0]..=t.0 + by[0]).fold(key, |h, x| hash(h, one((x, t.1))))
            })
        };
        texels
            .iter()
            .map(|&t| {
                let all = (t.1 - by[1]..=t.1 + by[1]).fold(key, |h, y| hash(h, row((t.0, y))));
                (t, all)
            })
            .collect()
    }

    /// The value drawn at a pixel of the target; 0 where nothing is.
    fn draws(&self, at: Cell, inner: Option<&Self>) -> u64 {
        let f = &self.frame;
        let c = (at.0 - f.origin[0], at.1 - f.origin[1]);
        let opacity = u64::from(f.opacity.to_bits());
        if f.opacity == 0.0 {
            return 0;
        }
        match f.draw {
            Draw::Effect if has(shown(f), at) => {
                let (x, y) = (
                    drawn_from(c.0, f.kernel.level),
                    drawn_from(c.1, f.kernel.level),
                );
                let four = [(x.0, y.0), (x.1, y.0), (x.0, y.1), (x.1, y.1)];
                four.iter().fold(hash(opacity, place(c)), |h, t| {
                    hash(h, self.texels.get(t).copied().unwrap_or(UNMADE))
                })
            }
            Draw::Input if has(f.bounds.intersection(f.clip), at) => {
                // A backdrop's fallback is its content over the sharp
                // backdrop: here, nothing.
                match self.source {
                    Source::Subtree(_) => hash(opacity ^ 1, self.read(c, inner)),
                    Source::Beneath { .. } => 0,
                }
            }
            _ => 0,
        }
    }

    /// Makes what `step` asks for.
    fn make(&mut self, step: &Step, inner: Option<&Self>) {
        let o = self.frame.origin;
        let input: Vec<_> = step
            .input
            .iter()
            .map(|c| (c.0 - o[0], c.1 - o[1]))
            .map(|c| (c, self.read(c, inner)))
            .collect();
        self.pixels.extend(input);
        let output = self.blur(&step.output);
        self.texels.extend(output);
    }

    /// The same effect with both levels made anew over `r`.
    fn fresh(&self, r: &Regions, inner: Option<&Self>) -> Self {
        let source = match &self.source {
            Source::Subtree(v) => Source::Subtree(v.clone()),
            Source::Beneath { items, root } => Source::Beneath {
                items: items.clone(),
                root: *root,
            },
        };
        let mut layer = Self::new(self.slot.effect.0, self.frame.clone(), source);
        let all = Step {
            input: cells(r.input).collect(),
            output: cells(r.output.0).collect(),
            landing: BTreeSet::new(),
        };
        layer.make(&all, inner);
        layer
    }

    /// Forgets the values the policy no longer holds.
    fn prune(&mut self, policy: &dyn Policy) {
        let slot = self.slot;
        self.pixels
            .retain(|c, _| policy.holds(slot, Level::Input, *c));
        self.texels
            .retain(|c, _| policy.holds(slot, Level::Output, *c));
    }
}

fn place(c: Cell) -> u64 {
    (u64::from(c.0 as u32) << 32) | u64::from(c.1 as u32)
}

/// What an inner effect is cut to.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum InnerCut {
    /// The input its enclosing effect needs.
    Needed,
    /// The enclosing effect's visible output: too little.
    Visible,
}

pub struct World {
    pub display: PixelRect,
    pub outer: Layer,
    /// An effect inside `outer`, on its grid.
    pub inner: Option<Layer>,
    pub inner_cut: InnerCut,
    screen: HashMap<Cell, u64>,
}

/// A blur of a filled subtree of the given bounds, from the origin.
pub fn blur_layer(node: u64, own: PixelRect, origin: [i32; 2], kernel: Kernel) -> Layer {
    let far = rect(-10_000, -10_000, 10_000, 10_000);
    let frame = EffectFrame {
        draw: Draw::Effect,
        reads: Reads::Subtree,
        linear: [1.0, 0.0, 0.0, 1.0],
        fraction: [0.0; 2],
        target_scale: 1.0,
        kernel,
        origin,
        bounds: moved(own, origin),
        clip: far,
        target: far,
        opacity: 1.0,
        damage: Vec::new(),
    };
    let mut layer = Layer::new(node, frame, Source::Subtree(HashMap::new()));
    layer.edit(own, node);
    layer
}

/// A backdrop blur over a region of the display, with `items` beneath.
pub fn backdrop_layer(
    node: u64,
    region: PixelRect,
    kernel: Kernel,
    items: Vec<Item>,
    root: usize,
) -> Layer {
    let mut layer = blur_layer(node, PixelRect::EMPTY, [region.x0, region.y0], kernel);
    layer.frame.bounds = region;
    layer.frame.reads = Reads::Backdrop(Backdrop {
        root: NodeId(1_000 + root as u64),
        grant: 0,
        clip: (1, 1),
        beneath: Vec::new(),
    });
    layer.source = Source::Beneath { items, root };
    layer
}

/// What a step computed for the outer effect and for the inner one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Made {
    pub outer: (usize, usize),
    pub inner: (usize, usize),
}

impl World {
    pub fn new(display: PixelRect, outer: Layer, inner: Option<Layer>) -> Self {
        Self {
            display,
            outer,
            inner,
            inner_cut: InnerCut::Needed,
            screen: HashMap::new(),
        }
    }

    /// Runs one frame. `Ok` with what was made, in pixels of input and
    /// texels of output, if the display is as a frame made from nothing;
    /// else the first wrong pixel.
    pub fn step(&mut self, policy: &mut dyn Policy) -> Result<Made, String> {
        let mut made = Made::default();
        let o = self.outer.frame.origin;
        // A backdrop's edits are on the display already.
        let at = match self.outer.source {
            Source::Subtree(_) => o,
            Source::Beneath { .. } => [0, 0],
        };
        let edits = std::mem::take(&mut self.outer.edits);
        let mut damage: Vec<PixelRect> = edits.iter().map(|r| moved(*r, at)).collect();
        let needs = policy.regions(&self.outer.frame_with(self.display, Vec::new()));

        // The inner effect first, on the outer one's grid.
        if let Some(inner) = &mut self.inner {
            let f = &self.outer.frame;
            let target = match (f.draw, self.inner_cut) {
                // The outer one is not there: the inner is drawn straight.
                (Draw::Input, _) => self.display.intersection(f.clip),
                (_, InnerCut::Needed) => needs.input,
                (_, InnerCut::Visible) => needs.visible,
            };
            let own = std::mem::take(&mut inner.edits);
            let own = own.iter().map(|r| moved(*r, inner.frame.origin)).collect();
            let step = policy.frame(inner.slot, &inner.frame_with(moved(target, back(o)), own));
            made.inner = (step.input.len(), step.output.len());
            inner.make(&step, None);
            inner.prune(policy);
            damage.extend(runs(&step.landing).into_iter().map(|r| moved(r, o)));
        }

        let step = policy.frame(
            self.outer.slot,
            &self.outer.frame_with(self.display, damage),
        );
        made.outer = (step.input.len(), step.output.len());
        self.outer.make(&step, self.inner.as_ref());
        self.outer.prune(policy);
        for &c in step.landing.iter().filter(|c| has(self.display, **c)) {
            self.screen
                .insert(c, self.outer.draws(c, self.inner.as_ref()));
        }

        self.compare().map(|()| made)
    }

    /// The display against one made from nothing.
    fn compare(&self) -> Result<(), String> {
        let f = self.outer.frame_with(self.display, Vec::new());
        let needs = plain_regions(&f);
        let o = back(f.origin);
        let inner = self.inner.as_ref().map(|inner| {
            // Over all that either way of drawing the outer one could show.
            let all = needs.input.union(self.display.intersection(f.clip));
            let target = moved(all, o);
            let r = plain_regions(&inner.frame_with(target, Vec::new()));
            inner.fresh(&r, None)
        });
        let outer = self.outer.fresh(&needs, inner.as_ref());
        for c in cells(self.display) {
            let shows = self.screen.get(&c).copied().unwrap_or(0);
            if shows != outer.draws(c, inner.as_ref()) {
                return Err(format!("the display is stale at {c:?}"));
            }
        }
        Ok(())
    }
}

/// Rects that cover exactly `cells`: a run a row.
fn runs(cells: &BTreeSet<Cell>) -> Vec<PixelRect> {
    let mut by_row: Vec<Cell> = cells.iter().map(|c| (c.1, c.0)).collect();
    by_row.sort_unstable();
    let mut runs: Vec<PixelRect> = Vec::new();
    for (y, x) in by_row {
        match runs.last_mut() {
            Some(r) if r.y0 == y && r.x1 == x => r.x1 += 1,
            _ => runs.push(rect(x, y, x + 1, y + 1)),
        }
    }
    runs
}
