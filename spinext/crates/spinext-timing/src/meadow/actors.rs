// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What moves in the meadow, drawn anew each frame: the persimmon who
//! runs, the chicks who follow, a bee, butterflies, snails, coins, flowers
//! that sway, the windmill's sails, the sun's halo. Each function draws
//! one of them, standing at `at`'s origin unless it says otherwise, from
//! numbers that the frame's number gives.

use std::f64::consts::{PI, TAU};

use spinext_core::Color;

use super::art::{BLUSH, CREAM, GRASS, INK, Kit, LEAF};
use super::shapes::{Affine, Drawing, rgb};

/// The persimmon's tones: shade, middle, light.
const FRUIT: [Color; 3] = [rgb(0xee_7440), rgb(0xff_9850), rgb(0xff_b06a)];
/// Its scarf's: shade and light.
const SCARF: [Color; 2] = [rgb(0x2f_9c9b), rgb(0x4d_c2b8)];
/// Its boots'.
const BOOT: [Color; 2] = [rgb(0x7c_4a44), rgb(0x99_6054)];

/// The chicks' tones, each its shade, body, light.
pub const DOWN: [[Color; 3]; 3] = [
    [rgb(0xf4_bd48), rgb(0xff_d862), rgb(0xff_e98f)],
    [rgb(0xf0_94ab), rgb(0xff_b6c6), rgb(0xff_d2dc)],
    [rgb(0x7f_bfe3), rgb(0xa2_d8f2), rgb(0xc6_eafa)],
];

/// How something stands or runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// Its steps so far, in turns: a step of each foot a turn.
    pub steps: f64,
    /// Whether it is in the air.
    pub airborne: bool,
    /// How steeply it rises, up positive.
    pub rise: f64,
    /// How tall it is squashed or stretched to; 1 at rest.
    pub tall: f64,
    /// How open its eyes are, 0 to 1.
    pub open: f64,
}

/// How open eyes are at frame `f` that blink every `every` frames, a blink
/// lasting 16.
pub fn blink(f: u64, every: u64) -> f64 {
    let at = f % every;
    if at >= 16 {
        return 1.0;
    }
    (at as f64 / 8.0 - 1.0).abs()
}

/// An eye at (x, y), `r` high.
fn eye(k: &Kit, d: &mut Drawing, at: Affine, [x, y]: [f64; 2], r: f64, open: f64) {
    let at = at.at(x, y);
    if open < 0.3 {
        d.fill(k.smile, at.scale(0.08 * r, -0.07 * r), INK);
        return;
    }
    d.fill(k.dot, at.scale(0.72 * r, r * open), INK);
    d.fill(
        k.dot,
        at.at(0.2 * r, -0.38 * r * open)
            .scale(0.28 * r, 0.3 * r * open),
        CREAM,
    );
    d.faint(
        k.dot,
        at.at(-0.22 * r, 0.42 * r * open)
            .scale(0.16 * r, 0.16 * r * open),
        CREAM,
        190,
    );
}

/// The hero: a persimmon with a scarf, about 135 high, running towards x.
pub fn hero(k: &Kit, d: &mut Drawing, at: Affine, p: Pose, f: u64) {
    let (rx, ry) = (62.0, 55.0);
    let wide = 1.0 / p.tall.sqrt();
    let (sin, cos) = (TAU * p.steps).sin_cos();
    let bob = if p.airborne { 0.0 } else { -5.0 * sin.abs() };
    let foot = |side: f64| {
        if p.airborne {
            // One forward and one back, toes down as it falls.
            let at = at.at(20.0 * side + 2.0, -6.0 - 4.0 * side);
            return at.turn(0.35 - 0.3 * side - 0.25 * p.rise);
        }
        let lift = (side * sin).max(0.0);
        let at = at.at(4.0 + 24.0 * side * cos, -8.0 - 15.0 * lift);
        at.turn(-0.5 * lift * side * cos + 0.25 * lift)
    };
    let boot = |d: &mut Drawing, at: Affine, color: Color| {
        d.fill(k.boot, at, color);
    };
    // The body's own frame: its middle at (0, -66), leaning as it runs.
    let lean = if p.airborne { -0.16 * p.rise } else { 0.06 };
    let body = at
        .at(0.0, -12.0 + bob)
        .turn(lean)
        .scale(wide, p.tall)
        .at(0.0, -ry);
    let hand = |side: f64| {
        let swing = if p.airborne {
            -0.9 - 0.5 * side
        } else {
            side * cos
        };
        body.at(
            4.0 + 46.0 * swing.sin() - 6.0 * side,
            26.0 - 10.0 * swing.abs(),
        )
    };

    // The scarf's ends fly behind; each a leaf that waves.
    let wind = TAU * f as f64 / 46.0;
    for (i, color) in [SCARF[0], SCARF[1]].into_iter().enumerate() {
        let i = i as f64;
        let wave = 0.2 * (wind - 1.1 * i).sin() + 0.35 * p.rise;
        let a = body.at(-46.0, 22.0).turn(PI - 0.02 - 0.32 * i + wave);
        d.fill(k.leaf, a.scale(74.0 - 14.0 * i, 24.0), color);
    }
    boot(d, foot(-1.0), BOOT[0]);
    d.fill(k.dot, hand(-1.0).scale(13.0, 12.0), FRUIT[0]);

    let round = body.scale(rx, ry);
    d.fill(k.fruit, round, FRUIT[0]);
    d.inside(k.fruit, round);
    d.fill(k.fruit, round.at(-0.05, -0.13), FRUIT[1]);
    d.fill(k.dot, body.at(-12.0, -26.0).scale(46.0, 34.0), FRUIT[2]);
    d.faint(
        k.dot,
        body.at(-26.0, -36.0).turn(-0.5).scale(15.0, 7.0),
        CREAM,
        150,
    );
    d.fill(k.scarf, body.at(0.0, 52.0), SCARF[0]);
    d.fill(k.scarf, body.at(0.0, 45.0), SCARF[1]);
    d.end();

    // Its face, turned the way it runs.
    let face = body.at(18.0, -6.0);
    for x in [-18.0, 20.0] {
        eye(k, d, face, [x, -6.0], 13.0, p.open);
    }
    for x in [-33.0, 33.0] {
        d.faint(k.dot, face.at(x, 11.0).scale(8.5, 6.0), BLUSH, 165);
    }
    if p.airborne {
        let m = face.at(1.0, 5.0).scale(0.85, 0.95);
        d.fill(k.mouth, m, rgb(0x9b_3b45));
        d.inside(k.mouth, m);
        d.fill(k.dot, m.at(0.0, 13.0).scale(7.0, 5.5), rgb(0xff_8d88));
        d.end();
    } else {
        d.fill(k.smile, face.at(1.0, 6.0).scale(0.75, 0.8), INK);
    }

    // Its leaves, which lag behind when it leaps and lands.
    let lag = 0.3 * p.rise + 0.5 * (1.0 - p.tall);
    let crown = body.at(0.0, -ry + 4.0);
    for (i, turn) in [-2.95, -0.2, -2.35, -0.8].into_iter().enumerate() {
        let side = if i % 2 == 0 { -1.0 } else { 1.0 };
        let a = crown.turn(turn + side * lag);
        let color = if i < 2 { LEAF[0] } else { LEAF[1] };
        d.fill(k.leaf, a.scale(42.0, 26.0), color);
    }
    let stalk = crown
        .at(0.0, -2.0)
        .turn(-1.45 + 0.12 * wind.sin() - 0.25 * p.rise);
    d.fill(k.leaf, stalk.at(-4.0, 0.0).scale(26.0, 11.0), LEAF[0]);
    d.fill(
        k.leaf,
        stalk.at(17.0, 0.0).turn(0.7).scale(28.0, 19.0),
        LEAF[2],
    );

    boot(d, foot(1.0), BOOT[1]);
    d.fill(k.dot, hand(1.0).scale(13.0, 12.0), FRUIT[1]);
    d.fill(k.dot, hand(1.0).at(-3.0, -3.0).scale(8.0, 7.0), FRUIT[2]);
}

/// A chick, about 72 high.
pub fn chick(k: &Kit, d: &mut Drawing, at: Affine, tones: [Color; 3], p: Pose) {
    let feet = rgb(0xf0_9046);
    let (sin, cos) = (TAU * p.steps).sin_cos();
    for side in [-1.0, 1.0] {
        let a = if p.airborne {
            at.at(9.0 * side - 3.0, 0.0).turn(0.7)
        } else {
            at.at(1.0 + 10.0 * side * cos, -2.0 - 6.0 * (side * sin).max(0.0))
        };
        d.fill(k.dot, a.scale(8.0, 4.5), feet);
    }
    let hop = if p.airborne { 0.0 } else { 7.0 * sin.abs() };
    let wide = 1.0 / p.tall.sqrt();
    let body = at
        .at(0.0, -4.0 - hop)
        .turn(-0.14 * p.rise)
        .scale(wide, p.tall)
        .at(0.0, -30.0);
    // The tuft and the tail, under the body.
    for (turn, long) in [(-2.0, 17.0), (-1.45, 20.0), (-0.95, 15.0)] {
        let a = body.at(2.0, -26.0).turn(turn - 0.3 * p.rise);
        d.fill(k.leaf, a.scale(long, 10.0), tones[0]);
    }
    let tail = body.at(-26.0, 4.0).turn(PI + 0.45);
    d.fill(k.leaf, tail.scale(19.0, 16.0), tones[0]);
    d.toned(k.dot, body.scale(32.0, 30.0), tones, [-0.08, -0.16]);

    eye(k, d, body, [6.0, -6.0], 6.6, p.open);
    eye(k, d, body, [24.0, -6.0], 6.0, p.open);
    d.fill(
        k.beak,
        body.at(13.0, 2.0)
            .scale(0.95, if p.airborne { 0.95 } else { 0.7 }),
        rgb(0xf5_8f3c),
    );
    d.faint(k.dot, body.at(2.0, 6.0).scale(5.5, 3.8), BLUSH, 130);
    let flap = if p.airborne {
        0.9 * (TAU * 6.0 * p.steps).sin()
    } else {
        0.25 * sin
    };
    let wing = body.at(-7.0, 5.0).turn(PI - 0.35 + flap);
    d.fill(k.leaf, wing.scale(25.0, 21.0), tones[0]);
}

/// A bumblebee, its middle at the origin, at frame `f`.
pub fn bee(k: &Kit, d: &mut Drawing, at: Affine, f: u64) {
    let beat = (TAU * (f % 8) as f64 / 8.0).sin();
    let wing = |turn: f64| {
        let a = at.at(-2.0, -14.0).turn(turn);
        a.scale(28.0, 19.0 * (0.75 + 0.25 * beat))
    };
    d.faint(k.leaf, wing(-2.1 - 0.25 * beat), CREAM, 170);
    let body = at.turn(-0.12).scale(24.0, 18.0);
    d.fill(k.dot, body, rgb(0xf3_b43c));
    d.inside(k.dot, body);
    d.fill(k.dot, body.at(-0.06, -0.2), rgb(0xff_d257));
    for x in [-0.95, -0.38] {
        d.fill(k.unit, body.at(x, -1.0).scale(0.28, 2.0), INK);
    }
    d.end();
    d.faint(k.leaf, wing(-1.5 + 0.3 * beat), CREAM, 215);
    eye(k, d, at, [11.0, -3.0], 5.0, 1.0);
    d.faint(k.dot, at.at(6.0, 4.0).scale(3.8, 2.6), BLUSH, 170);
    d.fill(k.smile, at.at(13.0, 4.0).scale(0.25, 0.28), INK);
    for turn in [-1.2, -0.75] {
        let a = at.at(13.0, -12.0).turn(turn);
        d.fill(k.leaf, a.scale(13.0, 3.6), INK);
        d.fill(k.dot, a.at(13.0, 0.0).scale(2.5, 2.5), INK);
    }
}

/// A butterfly in `colors` (wing, marks), its middle at the origin, its
/// wings `open` 0 to 1.
pub fn butterfly(k: &Kit, d: &mut Drawing, at: Affine, colors: [Color; 2], open: f64) {
    let open = 0.2 + 0.8 * open;
    let far = at.at(2.0, 0.0).scale(-0.82 * open, 0.94);
    d.faint(k.wing, far, colors[0], 215);
    let near = at.scale(open, 1.0);
    d.fill(k.wing, near, colors[0]);
    d.fill(k.wing_marks, near, colors[1]);
    d.fill(k.dot, at.at(0.0, 1.0).scale(3.0, 12.0), INK);
}

/// A snail, about 60 high, going towards x, at frame `f`.
pub fn snail(k: &Kit, d: &mut Drawing, at: Affine, f: u64) {
    let creep = (TAU * (f % 180) as f64 / 180.0).sin();
    let body = at.scale(1.0 + 0.05 * creep, 1.0 - 0.04 * creep);
    let skin = rgb(0xf3_d3ae);
    for (x, turn) in [(34.0, -1.75), (42.0, -1.2)] {
        let a = body.at(x, -32.0).turn(turn + 0.12 * creep);
        d.fill(k.unit, a.at(0.0, -1.8).scale(20.0, 3.6), skin);
        d.fill(k.dot, a.at(20.0, 0.0).scale(4.4, 4.4), INK);
        d.fill(k.dot, a.at(21.2, -0.4).scale(1.5, 1.5), CREAM);
    }
    d.fill(k.snail, body, skin);
    d.fill(k.smile, body.at(43.0, -22.0).scale(0.35, 0.4), INK);
    d.faint(k.dot, body.at(36.0, -21.0).scale(4.0, 2.8), BLUSH, 150);
    let shell = body.at(-6.0, -32.0).scale(27.0, 27.0);
    let tones = [rgb(0xa9_7fc4), rgb(0xc4_9cdc), rgb(0xdb_baee)];
    d.toned(k.dot, shell, tones, [-0.08, -0.12]);
    d.fill(k.spiral, shell, tones[0]);
}

/// A coin turned by `angle` about its upright axis, 25 in radius, its
/// middle at the origin.
pub fn coin(k: &Kit, d: &mut Drawing, at: Affine, angle: f64) {
    let (sin, cos) = angle.sin_cos();
    // Never edge on: at least 3 units show.
    let turned = cos.abs().max(0.12) * cos.signum();
    let edge = at.at(5.0 * sin * cos.signum(), 0.0);
    let face = |r: f64| at.scale(r * turned.abs(), r);
    d.fill(k.dot, edge.scale(25.0 * turned.abs(), 25.0), rgb(0xdb_8a2c));
    d.fill(k.dot, face(25.0), rgb(0xf6_b53d));
    d.fill(k.dot, face(20.0), rgb(0xff_d95f));
    d.fill(k.star, at.scale(13.0 * turned, 13.0), rgb(0xff_f2b0));
}

/// What is left of a coin `age` (0 to 1) after it was taken: stars that
/// fly apart and fade.
pub fn sparkle(k: &Kit, d: &mut Drawing, at: Affine, age: f64) {
    let out = 18.0 + 52.0 * (1.0 - (1.0 - age) * (1.0 - age));
    let fade = (255.0 * (1.0 - age * age)) as u8;
    for i in 0..6 {
        let a = at.turn(TAU * f64::from(i) / 6.0 + 0.4).at(out, 0.0);
        let r = (if i % 2 == 0 { 11.0 } else { 7.0 }) * (1.0 - 0.6 * age);
        let color = if i % 2 == 0 { rgb(0xff_e36e) } else { CREAM };
        d.faint(k.star, a.turn(2.0 * age).scale(r, r), color, fade);
    }
}

/// A puff of dust or smoke of radius `r`.
pub fn puff(k: &Kit, d: &mut Drawing, at: Affine, r: f64, opacity: u8) {
    d.faint(k.dot, at.scale(r, r), CREAM, opacity);
}

/// The flowers' kinds.
pub const FLOWERS: usize = 4;

/// A flower of kind `kind`, 44 to 62 high, bent by `bend` radians.
pub fn flower(k: &Kit, d: &mut Drawing, at: Affine, kind: usize, bend: f64) {
    let high = [52.0, 44.0, 62.0, 48.0][kind];
    let stem = at.turn(bend);
    d.fill(
        k.unit,
        stem.at(-2.0, -high).scale(4.0, high + 4.0),
        GRASS[0],
    );
    for (turn, y) in [(-0.6, -10.0), (PI + 0.55, -16.0)] {
        let a = stem.at(0.0, y).turn(turn);
        d.fill(k.leaf, a.scale(22.0, 10.0), GRASS[0]);
    }
    let head = stem.at(0.0, -high).turn(0.7 * bend);
    match kind {
        0 | 2 => {
            let petals = [CREAM, rgb(0xff_9fb8)][kind / 2];
            d.fill(k.petals, head, petals);
            d.fill(k.dot, head.scale(6.0, 6.0), rgb(0xff_c94d));
        }
        _ => {
            let [cup, light] = if kind == 1 {
                [rgb(0xf4_6f6f), rgb(0xff_948a)]
            } else {
                [rgb(0xb4_8ae0), rgb(0xcf_adf2)]
            };
            let a = head.at(0.0, 4.0);
            d.fill(k.tulip, a, cup);
            d.inside(k.tulip, a);
            d.fill(k.dot, a.at(-5.0, -8.0).scale(6.0, 14.0), light);
            d.end();
        }
    }
}

/// The windmill's sails turned by `angle`, their axle at the origin.
pub fn sails(k: &Kit, d: &mut Drawing, at: Affine, angle: f64) {
    let a = at.turn(angle);
    d.fill(k.cloth, a, CREAM);
    d.fill(k.sails, a, rgb(0xb2_7c58));
    d.fill(k.dot, at.scale(8.0, 8.0), rgb(0x94_6248));
}

/// The sun's halo about the origin: rings that breathe with `wave`, -1 to
/// 1.
pub fn halo(k: &Kit, d: &mut Drawing, at: Affine, wave: f64) {
    for (i, (r, opacity)) in [(310.0, 26), (236.0, 34), (176.0, 46), (128.0, 72)]
        .into_iter()
        .enumerate()
    {
        let side = if i % 2 == 0 { 1.0 } else { -0.6 };
        let r = r * (1.0 + 0.035 * side * wave);
        d.faint(k.dot, at.scale(r, r), rgb(0xff_f6cc), opacity);
    }
}
