// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the tests of design/035 share: scenes with whole charges, and a
//! reading of a scene that uses none of the crate's own rules.

// Each test file uses its own part of this module.
#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet};

use shapeland_effects::{
    Amount, Backdrop, Charge, Conditions, CostLimits, Decisions, Draw, EffectEntry, EffectFrame,
    Entry, Kernel, Limits, NodeId, Reads, Refusal, SessionId, SessionUse, ShadowEntry, Short,
    Spent, Verdict, ViewportEntry, blur_charge, decide, working_level,
};

use crate::common::{Rng, rect};

pub const ROOT: SessionId = SessionId(0);
/// A display whose area is 1000 bytes, so that it has 6000.
pub const DISPLAY: [u32; 2] = [25, 10];
pub const NORMAL: Conditions = Conditions {
    image_item: true,
    omits_effects: false,
};
/// Names nothing.
pub const NONE: CostLimits = CostLimits {
    area: None,
    passes: None,
    backdrops: 0,
    bytes: None,
};
pub const AMOUNTS: [Amount; 4] = [
    Amount::Area,
    Amount::Passes,
    Amount::Backdrops,
    Amount::Bytes,
];

pub fn charge(area: u64, passes: u64, images: u64, scratch: u64) -> Charge {
    Charge {
        area,
        passes,
        images,
        scratch,
    }
}

/// A `Blur`.
pub fn blur(node: u64, charge: Charge, inside: Vec<Entry>) -> Entry {
    Entry::Effect(EffectEntry {
        node: NodeId(node),
        backdrop: false,
        honoured: true,
        within_size: true,
        charge,
        inside,
    })
}

/// A `BackdropBlur` with nothing in it.
pub fn glass(node: u64, charge: Charge) -> Entry {
    Entry::Effect(EffectEntry {
        node: NodeId(node),
        backdrop: true,
        honoured: true,
        within_size: true,
        charge,
        inside: Vec::new(),
    })
}

pub fn shadow(node: u64, charge: Charge) -> Entry {
    Entry::Shadow(ShadowEntry {
        node: NodeId(node),
        within_size: true,
        charge,
    })
}

pub fn app(session: u64, limits: CostLimits, inside: Vec<Entry>) -> Entry {
    Entry::Viewport(ViewportEntry {
        session: SessionId(session),
        limits,
        inside,
    })
}

/// The charge of a frosted panel of `size` pixels whose first corner is that
/// of the display.
pub fn panel(size: [i32; 2], display: [i32; 2], sigma: f64) -> Charge {
    let bounds = rect(0, 0, size[0], size[1]);
    let level = working_level(sigma);
    let frame = EffectFrame {
        draw: Draw::Effect,
        reads: Reads::Backdrop(Backdrop {
            root: NodeId(1),
            grant: 0,
            clip: (1, 1),
            beneath: Vec::new(),
        }),
        linear: [1.0, 0.0, 0.0, 1.0],
        fraction: [0.0; 2],
        target_scale: 1.0,
        kernel: Kernel {
            sigma: [sigma; 2],
            level,
        },
        origin: [0, 0],
        bounds,
        clip: bounds,
        target: rect(0, 0, display[0], display[1]),
        opacity: 1.0,
        damage: Vec::new(),
    };
    blur_charge(&frame.regions(), level)
}

/// `count` blurs side by side, back to front, nodes from `first`.
pub fn blurs(first: u64, count: u64, charge: Charge) -> Vec<Entry> {
    (first..first + count)
        .map(|n| blur(n, charge, Vec::new()))
        .collect()
}

/// With no limit but those of the design.
pub fn run(scene: &[Entry]) -> Decisions {
    decide(ROOT, scene, DISPLAY, NORMAL, &Limits::DEFAULT)
}

pub fn drawn(d: &Decisions) -> Vec<u64> {
    let mut nodes: Vec<u64> = d
        .nodes
        .iter()
        .filter(|(_, v)| *v == Verdict::Drawn)
        .map(|(n, _)| n.0)
        .collect();
    nodes.sort_unstable();
    nodes
}

/// The one refusal of a node.
pub fn refusal(d: &Decisions, node: u64) -> Refusal {
    let mut of = d.refusals.iter().filter(|r| r.node.0 == node);
    let refusal = of.next().unwrap_or_else(|| panic!("{node} is not listed"));
    assert!(of.next().is_none(), "{node} is listed twice");
    *refusal
}

pub fn short(needed: u64, left: u64) -> Option<Short> {
    Some(Short { needed, left })
}

/// The one record of a session.
pub fn used(d: &Decisions, session: u64) -> SessionUse {
    let mut of = d.sessions.iter().filter(|u| u.session.0 == session);
    let used = of.next().expect("every session has a record");
    assert!(of.next().is_none(), "session {session} is listed twice");
    *used
}

/// One effect or shadow, read from a scene.
#[derive(Clone, Copy, Debug)]
pub struct Read {
    pub session: u64,
    /// Effect nodes on its path, itself counted; 0 for a shadow, which depth
    /// does not leave out.
    pub depth: u32,
    pub is_shadow: bool,
    pub backdrop: bool,
    pub honoured: bool,
    pub within_size: bool,
    pub charge: Charge,
}

/// A scene as the tests read it.
#[derive(Debug, Default)]
pub struct Reading {
    pub nodes: BTreeMap<u64, Read>,
    /// Every session, to those it embeds itself, back to front.
    pub children: BTreeMap<u64, Vec<u64>>,
    /// Every session but the root, to what is named for it.
    pub named: BTreeMap<u64, CostLimits>,
}

impl Reading {
    pub fn of(scene: &[Entry]) -> Self {
        let mut r = Self::default();
        r.children.insert(ROOT.0, Vec::new());
        r.read(scene, ROOT.0, 0);
        r
    }

    fn read(&mut self, entries: &[Entry], session: u64, depth: u32) {
        for entry in entries {
            match entry {
                Entry::Effect(e) => {
                    let read = Read {
                        session,
                        depth: depth + 1,
                        is_shadow: false,
                        backdrop: e.backdrop,
                        honoured: e.honoured,
                        within_size: e.within_size,
                        charge: e.charge,
                    };
                    assert!(self.nodes.insert(e.node.0, read).is_none());
                    self.read(&e.inside, session, depth + 1);
                }
                Entry::Shadow(s) => {
                    let read = Read {
                        session,
                        depth: 0,
                        is_shadow: true,
                        backdrop: false,
                        honoured: true,
                        within_size: s.within_size,
                        charge: s.charge,
                    };
                    assert!(self.nodes.insert(s.node.0, read).is_none());
                }
                Entry::Viewport(v) => {
                    let of = v.session.0;
                    self.children.entry(session).or_default().push(of);
                    self.children.insert(of, Vec::new());
                    self.named.insert(of, v.limits);
                    self.read(&v.inside, of, depth);
                }
            }
        }
    }

    /// A session and all that is embedded in it, at any depth.
    pub fn within(&self, session: u64) -> BTreeSet<u64> {
        let inside = self.children[&session].iter();
        let mut all: BTreeSet<u64> = inside.flat_map(|c| self.within(*c)).collect();
        all.insert(session);
        all
    }

    /// What the nodes that `which` picks add up to, with one scratch for
    /// each session: the largest.
    pub fn sum(&self, which: impl Fn(u64, &Read) -> bool) -> Spent {
        let mut sum = Spent::default();
        let mut scratch: BTreeMap<u64, u64> = BTreeMap::new();
        for (_, read) in self.nodes.iter().filter(|(n, r)| which(**n, r)) {
            sum.area += read.charge.area;
            sum.passes += read.charge.passes;
            sum.backdrops += u32::from(read.backdrop);
            sum.bytes += read.charge.images;
            let most = scratch.entry(read.session).or_default();
            *most = (*most).max(read.charge.scratch);
        }
        sum.bytes += scratch.values().sum::<u64>();
        sum
    }
}

/// How a random scene is made.
pub struct Making {
    /// Charges are up to these.
    pub most: Charge,
    /// Backdrop regions named on every viewport, if limits are not.
    pub granted: u32,
    /// Whether viewports name limits.
    pub names: bool,
    /// Whether some effects are not honoured and some images too large.
    pub odd: bool,
}

/// A random scene of about `size` entries, its nodes and its sessions each
/// numbered from 1.
pub fn random_scene(rng: &mut Rng, size: i32, making: &Making) -> Vec<Entry> {
    let mut maker = Maker {
        rng,
        making,
        left: size,
        node: 0,
        session: 0,
    };
    let mut scene = Vec::new();
    while maker.left > 0 {
        scene.extend(maker.fill(0));
    }
    scene
}

struct Maker<'a> {
    rng: &'a mut Rng,
    making: &'a Making,
    left: i32,
    node: u64,
    session: u64,
}

impl Maker<'_> {
    fn up_to(&mut self, most: u64) -> u64 {
        self.rng.int(0, most as i32 + 1) as u64
    }

    fn fill(&mut self, nesting: u32) -> Vec<Entry> {
        let mut entries = Vec::new();
        while self.left > 0 && !self.rng.one_in(4) {
            self.left -= 1;
            entries.push(match self.rng.int(0, 6) {
                0 => self.shadow(),
                1 | 2 => self.viewport(nesting),
                _ => self.effect(nesting),
            });
        }
        entries
    }

    fn inside(&mut self, nesting: u32) -> Vec<Entry> {
        if nesting < 8 {
            self.fill(nesting + 1)
        } else {
            Vec::new()
        }
    }

    fn shadow(&mut self) -> Entry {
        self.node += 1;
        let most = self.making.most;
        // Now and then a path shadow, whose raster has an area.
        let area = if self.rng.one_in(3) {
            self.up_to(most.area)
        } else {
            0
        };
        Entry::Shadow(ShadowEntry {
            node: NodeId(self.node),
            within_size: !(self.making.odd && self.rng.one_in(8)),
            charge: charge(area, 0, self.up_to(most.images), 0),
        })
    }

    fn effect(&mut self, nesting: u32) -> Entry {
        self.node += 1;
        let most = self.making.most;
        Entry::Effect(EffectEntry {
            node: NodeId(self.node),
            backdrop: self.rng.one_in(4),
            honoured: !(self.making.odd && self.rng.one_in(8)),
            within_size: !(self.making.odd && self.rng.one_in(8)),
            charge: Charge {
                area: self.up_to(most.area),
                passes: self.up_to(most.passes),
                images: self.up_to(most.images),
                scratch: self.up_to(most.scratch),
            },
            inside: self.inside(nesting),
        })
    }

    fn viewport(&mut self, nesting: u32) -> Entry {
        self.session += 1;
        let session = SessionId(self.session);
        let most = self.making.most;
        let mut limits = CostLimits {
            backdrops: self.making.granted,
            ..NONE
        };
        if self.making.names {
            limits.area = self.rng.one_in(3).then(|| self.up_to(5 * most.area));
            limits.passes = self.rng.one_in(3).then(|| self.up_to(5 * most.passes));
            limits.bytes = self.rng.one_in(3).then(|| self.up_to(5 * most.images));
            limits.backdrops = self.up_to(4) as u32;
        }
        Entry::Viewport(ViewportEntry {
            session,
            limits,
            inside: self.inside(nesting),
        })
    }
}

/// Of a sum, one amount.
pub fn part(of: Spent, amount: Amount) -> u64 {
    match amount {
        Amount::Area => of.area,
        Amount::Passes => of.passes,
        Amount::Backdrops => of.backdrops.into(),
        Amount::Bytes => of.bytes,
    }
}

/// Of what is named, one amount; `None` where nothing is.
pub fn name(limits: CostLimits, amount: Amount) -> Option<u64> {
    match amount {
        Amount::Area => limits.area,
        Amount::Passes => limits.passes,
        Amount::Backdrops => Some(limits.backdrops.into()),
        Amount::Bytes => limits.bytes,
    }
}
