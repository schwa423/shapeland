// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The meadow: a small side scroller drawn by code, macOS only. A
//! persimmon in a scarf runs through it, leaps to floating platforms and
//! takes coins, three chicks after it, below a sun with a halo, clouds,
//! mountains and hills. It is a game's scene to look at (the demo's scene
//! `meadow`) and to time (the `game` units `meadow-...`), its counts those
//! of its art.
//!
//! - [`shapes`]: outlines, affine maps, drawings.
//! - [`art`]: what stands still.
//! - [`actors`]: what moves.
//! - [`track`]: the way through the meadow, its leaps, platforms, coins.
//! - [`play`]: the meadow on a renderer.
//!
//! A [`Meadow`] is made for a surface; [`Meadow::moment`] gives the picture
//! of a frame by its number and nothing else. The unit is 1/1080 of the
//! surface's height; a wider surface shows more of the meadow. A second has
//! [`RATE`] frames.
//!
//! Back to front ([`Meadow::new`]): the sky's bands; the sun and its halo;
//! far clouds; mountains; near clouds and a balloon; far hills; near hills
//! with trees, houses and a windmill; the ground with trees, platforms and
//! flowers; the chicks, the hero, a bee; flowers and grass before them;
//! leaves close by. Each layer repeats after its own period, a whole
//! number of pixels, and moves by whole pixels at its own speed.
//!
//! **What is kept and what is made.** What stands still in its layer is a
//! sprite: its rasters are made once ([`Meadow::stills`]) and its instances
//! move with the layer. What changes its shape (the runners, coins,
//! flowers in the wind, sails, wings, the halo, smoke) is made again each
//! frame ([`Moment::makes`]) where it stands. Neither draws what is beside
//! the surface.

pub mod actors;
pub mod art;
pub mod play;
pub mod shapes;
#[cfg(test)]
mod tests;
pub mod track;

use std::collections::HashMap;
use std::f64::consts::TAU;

use spinext_core::{Color, Path, PathCommand, SurfaceSize};

use actors::Pose;
use art::Kit;
use shapes::{Affine, Drawing, Op, Shape, Shapes, bell_height, hash, rgb};
use track::{FLOATING, Footing, LAP};

/// Frames a second.
pub const RATE: f64 = 120.0;

/// The surface's height in units.
pub const HIGH: f64 = 1080.0;

/// The ground's height on the screen, units from the top.
const GROUND: f64 = 880.0;

/// The hero's place across the surface, a share of its width.
const HERO: f64 = 0.36;

/// The hero's speed, units a frame.
pub const RUN: f64 = 3.0;

/// The hero's place on the track at frame 0.
const START: f64 = 960.0;

/// A raster of a picture: one of [`Meadow::stills`], or of the moment's
/// [`Moment::makes`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Raster {
    /// Kept from the start.
    Still(usize),
    /// Made for this frame.
    Made(usize),
}

/// A raster to make: a shape under a map to pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Make {
    /// The shape.
    pub shape: Shape,
    /// Its map to pixels.
    pub at: Affine,
}

/// An instance: a raster moved by whole pixels, painted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    /// Its raster.
    pub raster: Raster,
    /// The pixels it is moved by.
    pub by: [i32; 2],
    /// Its colour, opaque.
    pub color: Color,
    /// Its opacity.
    pub opacity: u8,
    /// Its group, 0 for none, else one more than its index in
    /// [`Moment::groups`].
    pub group: u32,
}

/// A group of marks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroupMark {
    /// The group it is in, as [`Mark::group`].
    pub parent: u32,
    /// Its opacity.
    pub opacity: u8,
    /// The raster it is clipped to and the pixels that is moved by.
    pub clip: Option<(Raster, [i32; 2])>,
}

/// The picture of one frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Moment {
    /// The rasters this frame makes.
    pub makes: Vec<Make>,
    /// The instances in paint order.
    pub marks: Vec<Mark>,
    /// The groups, each after its parent.
    pub groups: Vec<GroupMark>,
}

impl Moment {
    /// Paints `ops`, whose fills' rasters `raster` gives, moved by `by`.
    fn paint(&mut self, ops: &[Op], by: [i32; 2], mut raster: impl FnMut(Make) -> Raster) {
        let mut open = vec![0];
        for op in ops {
            let group = open[open.len() - 1];
            match *op {
                Op::Fill {
                    shape,
                    at,
                    color,
                    opacity,
                } => self.marks.push(Mark {
                    raster: raster(Make { shape, at }),
                    by,
                    color,
                    opacity,
                    group,
                }),
                Op::Group { opacity, clip } => {
                    self.groups.push(GroupMark {
                        parent: group,
                        opacity,
                        clip: clip.map(|(shape, at)| (raster(Make { shape, at }), by)),
                    });
                    open.push(self.groups.len() as u32);
                }
                Op::End => _ = open.pop(),
            }
        }
    }

    /// Paints `d`, every raster of it made for this frame; a shape at one
    /// place filled and clipped to is made once.
    fn act(&mut self, d: &Drawing) {
        let mut makes = std::mem::take(&mut self.makes);
        let first = makes.len();
        self.paint(&d.ops, [0; 2], |make| {
            let same = makes[first..].iter().rposition(|m| *m == make);
            Raster::Made(match same {
                Some(i) => first + i,
                None => {
                    makes.push(make);
                    makes.len() - 1
                }
            })
        });
        self.makes = makes;
    }
}

/// What stands still in its layer: its rasters are kept.
struct Sprite {
    /// Its steps, each fill's shape an index of [`Meadow::stills`].
    ops: Vec<Op>,
    /// Its columns, from the first to past the last, pixels from its
    /// origin.
    columns: [i32; 2],
}

/// Something in a layer.
#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    Sprite(usize),
    /// The windmill's sails.
    Sails,
    /// Smoke from a chimney.
    Smoke,
    /// A flower, its kind and size.
    Flower(usize, f64),
    Snail,
    Coin,
    /// A butterfly, its colours.
    Butterfly(usize),
}

impl What {
    /// How far from its place it draws, units, unless it is a sprite.
    fn reach(self) -> f64 {
        match self {
            What::Sprite(_) => 0.0,
            What::Sails => 110.0,
            What::Smoke | What::Butterfly(_) => 190.0,
            What::Flower(..) => 90.0,
            What::Snail => 80.0,
            What::Coin => 90.0,
        }
    }
}

/// The hero's steps a lap, a whole number, as the chicks'.
const STEPS: f64 = 60.0;

/// The chicks: how far behind the hero, their size, their steps a lap, the
/// frames from blink to blink.
const CHICKS: [(f64, f64, f64, u64); 3] = [
    (142.0, 1.0, 100.0, 640),
    (238.0, 0.88, 112.0, 770),
    (322.0, 0.78, 128.0, 530),
];

/// Something at a place of a layer, units from its start and from the
/// surface's top.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Prop {
    what: What,
    x: f64,
    y: f64,
}

/// A layer: its props in paint order, repeated.
struct Layer {
    /// Pixels to its repetition.
    period: i64,
    /// Its speed to the left, units a frame.
    speed: f64,
    /// Where it starts: the pixels it has moved by at frame 0.
    start: i64,
    props: Vec<Prop>,
}

/// The layers.
pub const LAYERS: usize = 8;

/// How many of them are behind the runners.
const BEHIND: usize = 6;

/// The near hills: middle, half width, height, units; they stand on
/// [`NEAR_FOOT`].
const NEAR: [[f64; 3]; 8] = [
    [260.0, 640.0, 220.0],
    [940.0, 520.0, 160.0],
    [1580.0, 700.0, 262.0],
    [2300.0, 560.0, 176.0],
    [2960.0, 690.0, 240.0],
    [3660.0, 540.0, 168.0],
    [4320.0, 660.0, 250.0],
    [4990.0, 560.0, 190.0],
];
const NEAR_FOOT: f64 = 872.0;
/// The near hills' period, units.
const NEAR_LAP: f64 = 5400.0;

/// The near hills' height on the screen at `x`.
fn near_top(x: f64) -> f64 {
    let up = NEAR.iter().map(|&[m, a, h]| {
        let d = (x - m).rem_euclid(NEAR_LAP);
        bell_height(a, h, d.min(NEAR_LAP - d))
    });
    NEAR_FOOT - up.fold(0.0, f64::max)
}

/// A meadow for a surface.
pub struct Meadow {
    size: SurfaceSize,
    /// Pixels a unit.
    scale: f64,
    kit: Kit,
    /// The shapes, which the stills and every moment's makes name.
    shapes: Shapes,
    /// The rasters kept: each made once.
    stills: Vec<Make>,
    sprites: Vec<Sprite>,
    /// The sky's sprite and the sun's.
    sky: usize,
    sun: usize,
    layers: Vec<Layer>,
}

/// A meadow while it is made.
struct Maker {
    scale: f64,
    shapes: Shapes,
    stills: Vec<Make>,
    /// The stills by shape and map, bit for bit.
    known: HashMap<(Shape, [u64; 6]), usize>,
    sprites: Vec<Sprite>,
}

/// The box of a path's points under `at`: its columns.
fn columns(path: &Path, at: Affine) -> [f64; 2] {
    let mut out = [f64::INFINITY, f64::NEG_INFINITY];
    let mut add = |x: f64, y: f64| {
        let [x, _] = at.apply([x, y]);
        out = [out[0].min(x), out[1].max(x)];
    };
    for c in &path.commands {
        match *c {
            PathCommand::MoveTo(p) | PathCommand::LineTo(p) => add(p.x, p.y),
            PathCommand::QuadTo(a, p) => {
                add(a.x, a.y);
                add(p.x, p.y);
            }
            PathCommand::CubicTo(a, b, p) => {
                add(a.x, a.y);
                add(b.x, b.y);
                add(p.x, p.y);
            }
            PathCommand::Close => {}
        }
    }
    out
}

impl Maker {
    /// The sprite of what `draw` draws, `sx` by `sy` its size.
    fn sized(&mut self, [sx, sy]: [f64; 2], draw: impl FnOnce(&mut Shapes, &mut Drawing)) -> usize {
        let mut d = Drawing::default();
        draw(&mut self.shapes, &mut d);
        let root = Affine::ID.scale(sx * self.scale, sy * self.scale);
        let mut reach = [f64::INFINITY, f64::NEG_INFINITY];
        let mut clips = Vec::new();
        for op in &mut d.ops {
            let (shape, at) = match op {
                Op::Fill { shape, at, .. } => (shape, at),
                Op::Group { clip, .. } => {
                    clips.push(clip.is_some());
                    match clip {
                        Some((shape, at)) => (shape, at),
                        None => continue,
                    }
                }
                Op::End => {
                    clips.pop();
                    continue;
                }
            };
            *at = root.over(*at);
            // What is clipped shows within its clip only.
            if !clips.contains(&true) {
                let [a, b] = columns(&self.shapes.paths[shape.0], *at);
                reach = [reach[0].min(a), reach[1].max(b)];
            }
            let [m, t] = [&at.m[..], &at.t[..]];
            let mut bits = [0; 6];
            for (bits, v) in bits.iter_mut().zip(m.iter().chain(t)) {
                *bits = v.to_bits();
            }
            let make = Make {
                shape: *shape,
                at: *at,
            };
            let still = *self.known.entry((*shape, bits)).or_insert_with(|| {
                self.stills.push(make);
                self.stills.len() - 1
            });
            *shape = Shape(still);
        }
        self.sprites.push(Sprite {
            ops: d.ops,
            columns: [reach[0].floor() as i32, reach[1].ceil() as i32],
        });
        self.sprites.len() - 1
    }

    /// [`Self::sized`] at `k` times its size.
    fn sprite(&mut self, k: f64, draw: impl FnOnce(&mut Shapes, &mut Drawing)) -> usize {
        self.sized([k, k], draw)
    }
}

/// A place's list of props while it is made.
#[derive(Default)]
struct Row(Vec<Prop>);

impl Row {
    fn put(&mut self, what: What, x: f64, y: f64) {
        self.0.push(Prop { what, x, y });
    }

    fn sprite(&mut self, sprite: usize, x: f64, y: f64) {
        self.put(What::Sprite(sprite), x, y);
    }
}

/// Whether the place `x` of the ground is `margin` clear of every floating
/// platform.
fn open_sky(x: f64, margin: f64) -> bool {
    FLOATING
        .iter()
        .all(|&p| x < p.0 - margin || x > track::right_end(p) + margin)
}

impl Meadow {
    /// The meadow on a surface of `size`.
    pub fn new(size: SurfaceSize) -> Meadow {
        let scale = f64::from(size.height) / HIGH;
        let width = f64::from(size.width) / scale;
        let mut shapes = Shapes::default();
        let kit = Kit::new(&mut shapes);
        let k = &kit;
        let mut m = Maker {
            scale,
            shapes,
            stills: Vec::new(),
            known: HashMap::new(),
            sprites: Vec::new(),
        };
        let sky = m.sprite(1.0, |s, d| {
            for i in 0..art::SKY.len() {
                art::sky(s, d, i, width);
            }
        });
        let sun = m.sprite(1.0, |_, d| art::sun(k, d));

        let hero = (HERO * f64::from(size.width)).round() as i64;
        let ground = (START * scale).round() as i64 - hero;
        let layer = |lap: f64, speed: f64, start: i64, row: Row| Layer {
            period: (lap * scale).round() as i64,
            speed,
            start,
            props: row.0,
        };
        let layers = vec![
            layer(2900.0, 0.12, 0, far_clouds(&mut m, k)),
            layer(3300.0, 0.24, 0, mountains(&mut m)),
            layer(3700.0, 0.4, 0, near_clouds(&mut m, k)),
            layer(3900.0, 0.6, 0, far_hills(&mut m, k)),
            layer(NEAR_LAP, 1.3, 0, near_hills(&mut m, k)),
            layer(LAP, RUN, ground, behind(&mut m, k)),
            layer(LAP, RUN, ground, before(&mut m, k)),
            layer(4400.0, 4.8, 0, close(&mut m, k)),
        ];
        debug_assert_eq!(layers.len(), LAYERS);
        Meadow {
            size,
            scale,
            kit,
            shapes: m.shapes,
            stills: m.stills,
            sprites: m.sprites,
            sky,
            sun,
            layers,
        }
    }

    /// The surface.
    pub fn size(&self) -> SurfaceSize {
        self.size
    }

    /// The shapes' paths, by [`Shape`].
    pub fn paths(&self) -> &[Path] {
        &self.shapes.paths
    }

    /// The rasters kept from the start.
    pub fn stills(&self) -> &[Make] {
        &self.stills
    }

    /// The pixels layer `l` has moved to the left by at frame `f`, within
    /// its period.
    fn moved(&self, l: usize, f: u64) -> i64 {
        let layer = &self.layers[l];
        let way = (layer.speed * self.scale * f as f64).round() as i64;
        (way + layer.start).rem_euclid(layer.period)
    }

    /// The columns the place `x` of layer `l` is at at frame `f`, one for
    /// each repetition of which something from `reach[0]` to `reach[1]`
    /// pixels beside it shows, left to right.
    fn columns(&self, l: usize, f: u64, x: f64, reach: [i32; 2]) -> impl Iterator<Item = i32> {
        let period = self.layers[l].period;
        let at = (x * self.scale).round() as i64 - self.moved(l, f);
        let [a, b] = reach.map(i64::from);
        // The first repetition whose right end is past column 0.
        let first = at + period * (1 - b - at).div_euclid(period);
        let first = if first + b > 0 { first } else { first + period };
        let end = i64::from(self.size.width) - a;
        (0..)
            .map(move |n| first + n * period)
            .take_while(move |&c| c < end)
            .map(|c| c as i32)
    }

    /// A sprite moved by `by`.
    fn stand(&self, out: &mut Moment, sprite: usize, by: [i32; 2]) {
        out.paint(&self.sprites[sprite].ops, by, |make| {
            Raster::Still(make.shape.0)
        });
    }

    /// The hero's place on the track at frame `f`.
    pub fn place(&self, f: u64) -> f64 {
        (START + RUN * f as f64).rem_euclid(LAP)
    }

    /// How far the place `x` is before the hero at frame `f`, the shorter way
    /// about the lap: negative behind.
    fn ahead(&self, x: f64, f: u64) -> f64 {
        (x - self.place(f) + LAP / 2.0).rem_euclid(LAP) - LAP / 2.0
    }

    /// The picture of frame `f`, into `out`.
    pub fn moment(&self, f: u64, out: &mut Moment) {
        out.makes.clear();
        out.marks.clear();
        out.groups.clear();
        let s = self.scale;
        self.stand(out, self.sky, [0; 2]);
        // The sun, at the right, a little lower on a narrow surface.
        let sun = [
            (0.79 * f64::from(self.size.width)).round() as i32,
            (208.0 * s).round() as i32,
        ];
        let mut d = Drawing::default();
        let middle = Affine::ID.at(f64::from(sun[0]), f64::from(sun[1]));
        let breath = (TAU * (f % 600) as f64 / 600.0).sin();
        actors::halo(&self.kit, &mut d, middle.scale(s, s), breath);
        out.act(&d);
        self.stand(out, self.sun, sun);
        for l in 0..BEHIND {
            self.layer(out, l, f);
        }
        self.runners(out, f);
        for l in BEHIND..LAYERS {
            self.layer(out, l, f);
        }
    }

    /// Layer `l` at frame `f`.
    fn layer(&self, out: &mut Moment, l: usize, f: u64) {
        let mut d = Drawing::default();
        for (i, p) in self.layers[l].props.iter().enumerate() {
            let y = p.y * self.scale;
            if let What::Sprite(sprite) = p.what {
                let reach = self.sprites[sprite].columns;
                for x in self.columns(l, f, p.x, reach) {
                    self.stand(out, sprite, [x, y.round() as i32]);
                }
                continue;
            }
            let reach = (p.what.reach() * self.scale).ceil() as i32;
            for x in self.columns(l, f, p.x, [-reach, reach]) {
                d.ops.clear();
                let at = Affine::ID.at(f64::from(x), y);
                let at = at.scale(self.scale, self.scale);
                self.act(&mut d, p, i as u64, at, f);
                out.act(&d);
            }
        }
    }

    /// What prop `p`, number `i` of its layer, looks like at frame `f`,
    /// standing at `at`.
    fn act(&self, d: &mut Drawing, p: &Prop, i: u64, at: Affine, f: u64) {
        let k = &self.kit;
        // A wave of the period `n` frames, each prop at its own point of it.
        let wave = |n: u64, salt: u64| {
            let from = (hash(31 * i + salt) * n as f64) as u64;
            (TAU * ((f + from) % n) as f64 / n as f64).sin()
        };
        match p.what {
            What::Sprite(_) => {}
            What::Sails => {
                let angle = TAU * (f % 1440) as f64 / 1440.0;
                actors::sails(k, d, at.scale(0.62, 0.62), angle);
            }
            What::Smoke => {
                for n in 0..5 {
                    let age = ((f + 72 * n) % 360) as f64 / 360.0;
                    let x = 46.0 * age * age + 5.0 * (TAU * age).sin();
                    let fade = 190.0 * (1.0 - age) * (8.0 * age).min(1.0);
                    let puff = at.at(x, -120.0 * age);
                    actors::puff(k, d, puff, 5.0 + 13.0 * age, fade as u8);
                }
            }
            What::Flower(kind, size) => {
                let near = (self.ahead(p.x, f) + 25.0) / 80.0;
                let low = (1.0 - track::height(self.place(f))[0] / 60.0).max(0.0);
                let bend = 0.09 * wave(260, 1) + 0.03 * wave(97, 2);
                let push = 0.42 * low * (-near * near).exp();
                actors::flower(k, d, at.scale(size, size), kind, bend + push);
            }
            What::Snail => actors::snail(k, d, at, f),
            What::Coin => self.coin(d, p, at, f),
            What::Butterfly(c) => {
                let colors = [
                    [rgb(0xff_a8c0), rgb(0xff_e3ea)],
                    [rgb(0x8f_b8f0), rgb(0xdc_ebff)],
                    [rgb(0xff_cf6b), rgb(0xff_f3cf)],
                ][c];
                let at = at.at(
                    70.0 * wave(700, 3) + 26.0 * wave(310, 4),
                    46.0 * wave(430, 5) + 9.0 * wave(66, 6),
                );
                let open = 0.5 + 0.5 * wave(38, 7);
                let at = at.turn(0.25 + 0.2 * wave(310, 8));
                actors::butterfly(k, d, at, colors, open);
            }
        }
    }

    /// A coin: spinning until the hero is there, then a sparkle.
    fn coin(&self, d: &mut Drawing, p: &Prop, at: Affine, f: u64) {
        /// How far before the coin the hero takes it, and how far a
        /// sparkle lasts, units.
        const TAKEN: f64 = 34.0;
        const LASTS: f64 = 150.0;
        let past = f64::from(at.t[0] as i32) / self.scale;
        let past = HERO * f64::from(self.size.width) / self.scale - past + TAKEN;
        if past < 0.0 {
            let turn = TAU * (f % 132) as f64 / 132.0 + p.x / 200.0;
            let at = at.at(0.0, 4.0 * (turn + p.x).sin());
            actors::coin(&self.kit, d, at, turn);
        } else if past < LASTS {
            actors::sparkle(&self.kit, d, at, past / LASTS);
        }
    }

    /// The pose of a runner at the place `x` of the track that takes `steps`
    /// steps a lap, and its height.
    fn pose(&self, x: f64, steps: f64, open: f64) -> (Pose, f64) {
        let [height, slope] = track::height(x);
        let stretched = |slope: f64| 0.055 * slope.abs().min(2.4);
        // Crouched before a leap by so much.
        const READY: f64 = 0.16;
        let footing = track::footing(x);
        let tall = match footing {
            Footing::Firm { since, until } => {
                // Down after a landing, up, and to rest.
                let landed = 0.3 * (-since / 50.0).exp() * (since / 24.0).sin();
                let left = stretched(2.4) * (-since / 12.0).exp();
                1.0 + left - landed - READY * (1.0 - until / 60.0).max(0.0)
            }
            Footing::Air(since) => {
                let up = (since / 36.0).min(1.0);
                1.0 - READY + (READY + stretched(slope)) * up * up * (3.0 - 2.0 * up)
            }
        };
        let pose = Pose {
            steps: x * steps / LAP,
            airborne: matches!(footing, Footing::Air(_)),
            rise: (slope / 2.6).clamp(-1.0, 1.0),
            tall,
            open,
        };
        (pose, height)
    }

    /// The dust, the chicks, the hero and the bee at frame `f`.
    fn runners(&self, out: &mut Moment, f: u64) {
        let (k, s) = (&self.kit, self.scale);
        let hero = (HERO * f64::from(self.size.width)).round();
        let at = |x: f64, y: f64| {
            let feet = (GROUND + 8.0) * s;
            Affine::ID.at(hero + x * s, feet - y * s).scale(s, s)
        };
        let place = self.place(f);
        let mut d = Drawing::default();

        // Dust: a puff every 48 units on firm ground, larger at a landing.
        const EVERY: f64 = 48.0;
        let last = (place / EVERY).floor();
        for n in 0..5 {
            let x = (last - f64::from(n)) * EVERY;
            let behind = place - x;
            let Footing::Firm { since, .. } = track::footing(x) else {
                continue;
            };
            let age = behind / (5.0 * EVERY);
            let up = track::height(x)[0] + 6.0 + 20.0 * age;
            let r = 6.0 + 10.0 * age + if since < EVERY { 6.0 } else { 0.0 };
            let fade = 150.0 * (1.0 - age);
            actors::puff(k, &mut d, at(-behind - 22.0, up), r, fade as u8);
        }
        out.act(&d);

        // The chicks, last first, each at where the hero was.
        for (i, (behind, size, steps, every)) in CHICKS.into_iter().enumerate().rev() {
            d.ops.clear();
            let x = place - behind;
            let open = actors::blink(f + 200 * i as u64, every);
            let (pose, up) = self.pose(x, steps, open);
            let a = at(-behind, up).scale(size, size);
            actors::chick(k, &mut d, a, actors::DOWN[i], pose);
            out.act(&d);
        }

        d.ops.clear();
        let (pose, up) = self.pose(place, STEPS, actors::blink(f, 460));
        let a = at(0.0, up).scale(1.16, 1.16);
        actors::hero(k, &mut d, a, pose, f);
        out.act(&d);

        // The bee keeps ahead of the hero, a little above.
        d.ops.clear();
        let [now, next] = [0.0, 130.0].map(|x| track::height(place + x)[0]);
        let turn = |n: u64| TAU * (f % n) as f64 / n as f64;
        let (x, y) = (
            235.0 + 34.0 * turn(560).sin(),
            236.0 + 0.4 * (now + next) / 2.0 + 26.0 * turn(230).sin(),
        );
        actors::bee(k, &mut d, at(x, y), f);
        out.act(&d);
    }
}

/// Small clouds in the haze.
fn far_clouds(m: &mut Maker, k: &Kit) -> Row {
    let mut row = Row::default();
    let kinds = [(2, 0.8), (1, 0.62), (3, 0.5), (2, 0.6)]
        .map(|(kind, size)| m.sprite(size, |_, d| art::cloud(k, d, kind, false, 170)));
    for (kind, x, y) in [
        (0, 120.0, 330.0),
        (2, 520.0, 420.0),
        (1, 900.0, 250.0),
        (3, 1240.0, 390.0),
        (0, 1600.0, 440.0),
        (2, 1950.0, 300.0),
        (1, 2300.0, 410.0),
        (3, 2620.0, 260.0),
    ] {
        row.sprite(kinds[kind], x, y);
    }
    row
}

/// Mountains with snow.
fn mountains(m: &mut Maker) -> Row {
    let mut row = Row::default();
    for (x, a, h) in [
        (200.0, 420.0, 330.0),
        (640.0, 340.0, 250.0),
        (1130.0, 460.0, 390.0),
        (1660.0, 360.0, 270.0),
        (2130.0, 430.0, 350.0),
        (2640.0, 350.0, 240.0),
        (2990.0, 400.0, 300.0),
    ] {
        let sprite = m.sprite(1.0, |s, d| art::mountain(s, d, a, h));
        row.sprite(sprite, x, 770.0);
    }
    row
}

/// Fluffy clouds, one asleep, and a balloon.
fn near_clouds(m: &mut Maker, k: &Kit) -> Row {
    let mut row = Row::default();
    let sleepy = m.sprite(1.15, |_, d| art::cloud(k, d, 0, true, 255));
    let wide = m.sprite(1.0, |_, d| art::cloud(k, d, 3, false, 255));
    let round = m.sprite(1.0, |_, d| art::cloud(k, d, 1, false, 255));
    let small = m.sprite(1.0, |_, d| art::cloud(k, d, 2, false, 255));
    let balloon = m.sprite(1.0, |_, d| art::balloon(k, d));
    for (sprite, x, y) in [
        (small, 90.0, 190.0),
        (sleepy, 480.0, 300.0),
        (balloon, 860.0, 210.0),
        (round, 1130.0, 380.0),
        (small, 1390.0, 150.0),
        (wide, 1850.0, 432.0),
        (round, 2370.0, 136.0),
        (small, 2640.0, 380.0),
        (wide, 3080.0, 425.0),
        (round, 3480.0, 190.0),
    ] {
        row.sprite(sprite, x, y);
    }
    row
}

/// Hills in the haze, pines on them.
fn far_hills(m: &mut Maker, k: &Kit) -> Row {
    let mut row = Row::default();
    let tones = [
        [rgb(0x92_cebd), rgb(0xa2_dac8), rgb(0xb3_e4d2)],
        [rgb(0x9b_d3b9), rgb(0xab_dec4), rgb(0xbc_e8cf)],
    ];
    let hills = [
        [180.0, 560.0, 250.0],
        [820.0, 460.0, 190.0],
        [1380.0, 600.0, 285.0],
        [2020.0, 480.0, 205.0],
        [2620.0, 580.0, 265.0],
        [3280.0, 520.0, 215.0],
    ];
    const FOOT: f64 = 812.0;
    for (i, &[x, a, h]) in hills.iter().enumerate() {
        let hill = m.sprite(1.0, |s, d| art::hill(s, k, d, [a, h], tones[i % 2], 0));
        row.sprite(hill, x, FOOT);
    }
    let haze = [rgb(0x74_b8a8), rgb(0x84_c5b2), rgb(0x95_d1be)];
    let pines = [0.3, 0.38].map(|size| m.sprite(size, |_, d| art::pine(k, d, haze)));
    for (i, &[x, a, h]) in hills.iter().enumerate() {
        for n in 0..5 {
            let r = hash(700 + 10 * i as u64 + n);
            let x = x + a * (-0.3 + 0.15 * n as f64 + 0.09 * r);
            // On the highest hill there.
            let up = hills.map(|[m, a, h]| {
                let d = (x - m).rem_euclid(3900.0);
                bell_height(a, h, d.min(3900.0 - d))
            });
            let up = up.into_iter().fold(0.0, f64::max).max(0.3 * h);
            row.sprite(pines[(n % 2) as usize], x, FOOT - up + 5.0);
        }
    }
    row
}

/// Hills with trees, houses and a windmill.
fn near_hills(m: &mut Maker, k: &Kit) -> Row {
    let mut row = Row::default();
    let tones = [
        [rgb(0x74_c28d), rgb(0x86_cf9a), rgb(0x9d_dcab)],
        [rgb(0x7f_c785), rgb(0x92_d493), rgb(0xaa_e0a4)],
    ];
    for (i, &[x, a, h]) in NEAR.iter().enumerate() {
        let spots = 5 + i % 3;
        let hill = m.sprite(1.0, |s, d| {
            art::hill(s, k, d, [a, h], tones[i % 2], spots);
        });
        row.sprite(hill, x, NEAR_FOOT);
    }
    let house = m.sprite(0.62, |s, d| art::house(s, k, d));
    let mill = m.sprite(0.85, |s, d| art::windmill(s, k, d));
    let trees = [
        (0, art::LEAF, 0.44),
        (1, art::LIME, 0.4),
        (2, art::BLOSSOM, 0.46),
        (2, art::LEAF, 0.5),
    ]
    .map(|(kind, tones, size)| m.sprite(size, |_, d| art::tree(k, d, kind, tones)));
    let pine = m.sprite(0.5, |_, d| art::pine(k, d, art::LEAF));
    // What stands on the hills, and what trees keep clear of.
    let homes = [420.0, 2860.0, 3010.0, 4500.0];
    let mills = [1560.0, 4180.0];
    for i in 0..34u64 {
        let x = NEAR_LAP * (i as f64 + 0.7 * hash(900 + i)) / 34.0;
        let clear = |list: &[f64]| list.iter().all(|at| (x - at).abs() > 105.0);
        if !clear(&homes) || !clear(&mills) {
            continue;
        }
        let sprite = match (hash(1900 + i) * 5.0) as usize {
            4 => pine,
            n => trees[n],
        };
        row.sprite(sprite, x, near_top(x) + 5.0);
    }
    for x in homes {
        // Its smoke behind the roof of the next.
        let y = near_top(x) + 5.0;
        let [cx, cy] = art::CHIMNEY;
        row.put(What::Smoke, x + 0.62 * cx, y + 0.62 * cy);
        row.sprite(house, x, y);
    }
    for x in mills {
        let y = near_top(x) + 4.0;
        row.sprite(mill, x, y);
        row.put(
            What::Sails,
            x + 0.85 * art::AXLE[0],
            y + 0.85 * art::AXLE[1],
        );
    }
    row
}

/// The ground and what is on it, up to the runners.
fn behind(m: &mut Maker, k: &Kit) -> Row {
    let mut row = Row::default();
    let trees = [
        (0, art::LEAF, 1.2),
        (2, art::BLOSSOM, 1.12),
        (1, art::LIME, 1.05),
        (2, art::LEAF, 1.3),
    ]
    .map(|(kind, tones, size)| m.sprite(size, |_, d| art::tree(k, d, kind, tones)));
    let bushes = [
        (art::LEAF, rgb(0xf4_6f6f)),
        (art::LIME, rgb(0xff_c94d)),
        (art::BLOSSOM, rgb(0xd9_5f7f)),
    ]
    .map(|(tones, berry)| m.sprite(1.1, |_, d| art::bush(k, d, tones, berry)));
    let fence = m.sprite(1.0, art::fence);
    let mushrooms = [true, false].map(|awake| m.sprite(1.0, |s, d| art::mushroom(s, k, d, awake)));
    let small = m.sprite(0.6, |s, d| art::mushroom(s, k, d, false));
    let tuft = m.sprite(1.0, |_, d| art::tuft(k, d));
    let floating = [0, 1].map(|kind| m.sprite(1.0, |s, d| art::platform(s, k, d, kind)));
    let pieces: Vec<usize> = (0..art::GROUNDS)
        .map(|kind| m.sprite(1.0, |s, d| art::soil(s, k, d, kind)))
        .collect();
    let grass = m.sprite(1.0, |s, d| art::grass(s, k, d));

    let foot = GROUND + 5.0;
    for (i, x) in [
        90.0, 520.0, 1010.0, 1330.0, 3240.0, 3420.0, 3890.0, 4130.0, 6060.0, 6380.0, 6880.0,
        7010.0, 7450.0,
    ]
    .into_iter()
    .enumerate()
    {
        row.sprite(trees[[1, 2, 3, 1, 0, 2, 1, 3, 2, 0, 1, 2, 3][i]], x, foot);
    }
    for x in [560.0, 680.0, 800.0, 3520.0, 3640.0, 6560.0, 6680.0, 6800.0] {
        row.sprite(fence, x, foot);
    }
    for (i, x) in [
        330.0, 1180.0, 1700.0, 2330.0, 2760.0, 3330.0, 4020.0, 4700.0, 5250.0, 5830.0, 6250.0,
        7240.0,
    ]
    .into_iter()
    .enumerate()
    {
        row.sprite(bushes[(i * 2 + i / 3) % 3], x, foot);
    }
    for (i, &(x, up, kind)) in FLOATING.iter().enumerate() {
        let y = GROUND - up;
        let w = art::PLATFORMS[kind];
        row.sprite(tuft, x + 0.12 * w, y + 5.0);
        row.sprite(tuft, x + 0.84 * w, y + 5.0);
        row.sprite(small, x + if i % 2 == 0 { 0.9 } else { 0.08 } * w, y + 4.0);
        row.put(What::Flower(i % 4, 0.9), x + 0.3 * w, y + 5.0);
        row.put(What::Flower((i + 1) % 4, 0.8), x + 0.66 * w, y + 5.0);
        row.sprite(floating[kind], x, y);
    }
    let n = (LAP / art::GROUND_PIECE) as usize;
    for i in 0..n {
        let kind = (i * 2 + i / 5) % art::GROUNDS;
        row.sprite(pieces[kind], art::GROUND_PIECE * i as f64, GROUND);
    }
    for i in 0..n {
        row.sprite(grass, art::GROUND_PIECE * i as f64, GROUND);
    }
    for (i, x) in [230.0, 1930.0, 3180.0, 3590.0, 5560.0, 6640.0]
        .into_iter()
        .enumerate()
    {
        row.sprite(mushrooms[i % 2], x, foot + 1.0);
        row.sprite(small, x + 52.0, foot + 3.0);
    }
    for i in 0..46u64 {
        let x = LAP * (i as f64 + 0.8 * hash(40 + i)) / 46.0;
        row.sprite(tuft, x, foot + 1.0);
        let kind = (hash(140 + i) * actors::FLOWERS as f64) as usize;
        let size = 0.95 + 0.35 * hash(240 + i);
        row.put(What::Flower(kind, size), x + 34.0, foot + 2.0);
    }
    for x in [1090.0, 2700.0, 5000.0, 7150.0] {
        row.put(What::Snail, x, foot + 3.0);
    }
    for [x, up] in track::coins() {
        row.put(What::Coin, x, GROUND - up);
    }
    for i in 0..9u64 {
        let x = LAP * (i as f64 + 0.6 * hash(500 + i)) / 9.0;
        let up = if open_sky(x, 60.0) { 190.0 } else { 80.0 };
        row.put(What::Butterfly((i % 3) as usize), x, GROUND - up);
    }
    row
}

/// Flowers and tufts before the runners.
fn before(m: &mut Maker, k: &Kit) -> Row {
    let mut row = Row::default();
    let tuft = m.sprite(1.15, |_, d| art::tuft(k, d));
    for i in 0..34u64 {
        let x = LAP * (i as f64 + 0.75 * hash(60 + i)) / 34.0;
        row.sprite(tuft, x, GROUND + 25.0);
        if i % 2 == 0 {
            let kind = (hash(160 + i) * actors::FLOWERS as f64) as usize;
            row.put(What::Flower(kind, 0.8), x + 30.0, GROUND + 26.0);
        }
    }
    row
}

/// Tall grass close by, along the lower edge.
fn close(m: &mut Maker, k: &Kit) -> Row {
    let mut row = Row::default();
    let reeds =
        [[1.0, 1.0], [-1.25, 1.15], [0.8, 0.75]].map(|size| m.sized(size, |_, d| art::reeds(k, d)));
    for (i, x) in [
        60.0, 210.0, 900.0, 1420.0, 1540.0, 2130.0, 2700.0, 2830.0, 3420.0, 3980.0,
    ]
    .into_iter()
    .enumerate()
    {
        row.sprite(reeds[i % 3], x, HIGH + 34.0);
    }
    row
}
