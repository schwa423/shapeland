// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The meadow's shapes and what stands still in it: the sky's bands,
//! clouds, mountains, hills, trees, houses, the ground. Each function draws
//! one thing about its own origin, in units (1,080 to the surface's
//! height), most of them standing on y = 0.

use spinext_core::Color;

use super::shapes::{Affine, Drawing, Outline, Shape, Shapes, rgb};

/// The sky's bands, top to horizon.
pub const SKY: [Color; 9] = [
    rgb(0x7f_c6f1),
    rgb(0x8f_cff4),
    rgb(0xa0_d8f6),
    rgb(0xb2_e0f6),
    rgb(0xc5_e8f5),
    rgb(0xd8_eff1),
    rgb(0xea_f3e6),
    rgb(0xf8_f1d9),
    rgb(0xff_ebcb),
];

/// White, but warm.
pub const CREAM: Color = rgb(0xff_f9ee);
/// The darkest of the palette: eyes and mouths.
pub const INK: Color = rgb(0x4a_3440);
/// Cheeks.
pub const BLUSH: Color = rgb(0xff_7f7a);

/// A cloud's tones: its underside, its middle, its top.
const CLOUD: [Color; 3] = [rgb(0xc3_daf0), rgb(0xe2_eefa), rgb(0xff_ffff)];
/// The greens of a tree or bush.
pub const LEAF: [Color; 3] = [rgb(0x3f_9d64), rgb(0x57_b673), rgb(0x7a_cd89)];
/// A lime tree's.
pub const LIME: [Color; 3] = [rgb(0x74_b54c), rgb(0x92_ca5c), rgb(0xb3_dd76)];
/// A tree in blossom.
pub const BLOSSOM: [Color; 3] = [rgb(0xef_8fab), rgb(0xfa_b0c3), rgb(0xff_cfdb)];
/// Trunks and fences: shade and light.
const WOOD: [Color; 2] = [rgb(0x94_6248), rgb(0xb2_7c58)];
/// Red of roofs and mushrooms: shade, middle, light.
const ROOF: [Color; 3] = [rgb(0xd9_5f55), rgb(0xee_776a), rgb(0xf9_9385)];
/// Grass: shade, middle, light.
pub const GRASS: [Color; 3] = [rgb(0x4d_ad5a), rgb(0x6c_c663), rgb(0x92_dc78)];
/// Soil: deep, middle, pebble.
const SOIL: [Color; 3] = [rgb(0xc4_8552), rgb(0xd9_9d69), rgb(0xea_bf90)];

/// The clouds' kinds.
pub const CLOUDS: usize = 4;
/// The trees' kinds.
pub const TREES: usize = 3;
/// The widths a floating platform comes in, units.
pub const PLATFORMS: [f64; 2] = [280.0, 400.0];
/// The width of a piece of ground, units.
pub const GROUND_PIECE: f64 = 240.0;
/// The pieces of ground that differ.
pub const GROUNDS: usize = 3;
/// The height of the grass on the ground and on the platforms, units.
const TURF: f64 = 22.0;

/// The outlines that more than one drawing uses, or that are used at more
/// than one place.
#[derive(Clone, Debug)]
pub struct Kit {
    /// A circle of radius 1.
    pub dot: Shape,
    /// A box 1 unit square, its corner at the origin.
    pub unit: Shape,
    /// A leaf 1 long and 1 wide.
    pub leaf: Shape,
    /// A smile 20 wide.
    pub smile: Shape,
    /// A five-pointed star of radius 1.
    pub star: Shape,
    /// The daisy's petals, 13 in radius.
    pub petals: Shape,
    /// A tulip's cup, 22 high.
    pub tulip: Shape,
    clouds: [Shape; CLOUDS],
    crowns: [Shape; TREES],
    trunk: Shape,
    pine: Shape,
    bush: Shape,
    tuft: Shape,
    reeds: Shape,
    /// The squarish round of the persimmon's body, 1 in radius.
    pub fruit: Shape,
    /// A boot, its ankle at the origin, its toe towards x.
    pub boot: Shape,
    /// A scarf's band across the fruit.
    pub scarf: Shape,
    /// A wide open mouth, its top edge on y = 0, 20 wide.
    pub mouth: Shape,
    /// A bird's beak, 16 long.
    pub beak: Shape,
    /// A butterfly's wing, its root at the origin.
    pub wing: Shape,
    /// The marks of that wing.
    pub wing_marks: Shape,
    /// The windmill's four sails about their axle.
    pub sails: Shape,
    /// The cloth of those sails.
    pub cloth: Shape,
    /// A snail's body.
    pub snail: Shape,
    /// The turns of its shell, 1 in radius.
    pub spiral: Shape,
    balloon: Shape,
    gores: Shape,
}

impl Kit {
    /// The kit, its outlines added to `s`.
    pub fn new(s: &mut Shapes) -> Kit {
        let o = Outline::new;
        let sail = |o: Outline, i: usize| {
            let a = Affine::ID.turn(std::f64::consts::FRAC_PI_2 * i as f64);
            let p = |x: f64, y: f64| a.apply([x, y]);
            let corners = [p(-3.0, 0.0), p(-3.0, -92.0), p(3.0, -92.0), p(3.0, 0.0)];
            poly(o, &corners)
        };
        let cloth = |o: Outline, i: usize| {
            let a = Affine::ID.turn(std::f64::consts::FRAC_PI_2 * i as f64);
            let p = |x: f64, y: f64| a.apply([x, y]);
            let corners = [p(3.0, -20.0), p(3.0, -90.0), p(25.0, -90.0), p(21.0, -20.0)];
            poly(o, &corners)
        };
        Kit {
            dot: s.add(o().circle([0.0, 0.0, 1.0])),
            unit: s.add(o().m(0.0, 0.0).l(1.0, 0.0).l(1.0, 1.0).l(0.0, 1.0).z()),
            leaf: s.add(o().leaf(Affine::ID, 1.0, 1.0)),
            smile: s.add(o().smile(10.0, 7.0, 4.0)),
            star: s.add(o().star(5, 1.0, 0.55)),
            petals: s.add(o().petals(7, 8.0, 6.5, 4.4)),
            tulip: s.add(
                o().m(-9.0, -18.0)
                    .q(-5.0, -14.0, -4.0, -12.0)
                    .q(-2.0, -20.0, 0.0, -23.0)
                    .q(2.0, -20.0, 4.0, -12.0)
                    .q(5.0, -14.0, 9.0, -18.0)
                    .c([12.0, -6.0], [8.0, 0.0], [0.0, 0.0])
                    .c([-8.0, 0.0], [-12.0, -6.0], [-9.0, -18.0])
                    .z(),
            ),
            clouds: [
                o().slab([-165.0, -58.0, 190.0, 0.0], 29.0).circles(&[
                    [-138.0, -40.0, 40.0],
                    [-88.0, -74.0, 58.0],
                    [-12.0, -108.0, 86.0],
                    [74.0, -84.0, 66.0],
                    [136.0, -48.0, 46.0],
                    [-116.0, -10.0, 27.0],
                    [-62.0, -4.0, 34.0],
                    [4.0, -8.0, 38.0],
                    [70.0, -4.0, 34.0],
                    [128.0, -12.0, 28.0],
                ]),
                o().slab([-112.0, -46.0, 118.0, 0.0], 23.0).circles(&[
                    [-88.0, -34.0, 34.0],
                    [-40.0, -62.0, 50.0],
                    [24.0, -78.0, 60.0],
                    [84.0, -40.0, 38.0],
                    [-72.0, -8.0, 21.0],
                    [-30.0, -3.0, 26.0],
                    [20.0, -5.0, 29.0],
                    [68.0, -6.0, 25.0],
                ]),
                o().slab([-62.0, -30.0, 66.0, 0.0], 15.0).circles(&[
                    [-42.0, -26.0, 26.0],
                    [-2.0, -42.0, 38.0],
                    [42.0, -24.0, 25.0],
                    [-28.0, -4.0, 16.0],
                    [4.0, -2.0, 19.0],
                    [36.0, -4.0, 16.0],
                ]),
                o().slab([-228.0, -48.0, 226.0, 0.0], 24.0).circles(&[
                    [-206.0, -26.0, 26.0],
                    [-160.0, -50.0, 44.0],
                    [-92.0, -80.0, 64.0],
                    [-14.0, -62.0, 52.0],
                    [58.0, -98.0, 76.0],
                    [138.0, -66.0, 54.0],
                    [196.0, -32.0, 32.0],
                    [-180.0, -8.0, 24.0],
                    [-128.0, -4.0, 31.0],
                    [-66.0, -6.0, 34.0],
                    [-4.0, -4.0, 30.0],
                    [58.0, -6.0, 36.0],
                    [122.0, -4.0, 32.0],
                    [178.0, -8.0, 24.0],
                ]),
            ]
            .map(|o| s.add(o)),
            crowns: [
                o().circles(&[
                    [0.0, -176.0, 62.0],
                    [-46.0, -140.0, 44.0],
                    [46.0, -140.0, 44.0],
                    [0.0, -122.0, 50.0],
                    [-26.0, -206.0, 36.0],
                    [28.0, -204.0, 36.0],
                ]),
                o().circles(&[
                    [0.0, -150.0, 62.0],
                    [0.0, -196.0, 52.0],
                    [-24.0, -122.0, 40.0],
                    [24.0, -122.0, 40.0],
                ]),
                o().circles(&[
                    [-34.0, -164.0, 48.0],
                    [36.0, -160.0, 50.0],
                    [0.0, -200.0, 50.0],
                    [-62.0, -128.0, 34.0],
                    [64.0, -126.0, 34.0],
                    [0.0, -126.0, 44.0],
                ]),
            ]
            .map(|o| s.add(o)),
            trunk: s.add(
                o().m(-17.0, 4.0)
                    .q(-9.0, -30.0, -9.0, -130.0)
                    .l(9.0, -130.0)
                    .q(9.0, -30.0, 17.0, 4.0)
                    .z(),
            ),
            pine: s.add(
                [
                    [0.0, 150.0, 34.0],
                    [-44.0, 118.0, 42.0],
                    [-88.0, 90.0, 48.0],
                ]
                .iter()
                .fold(o(), |o, &[y, h, w]| {
                    // One skirt of the tree, its hem at y - 24.
                    let (hem, top) = (y - 24.0, y - 24.0 - h);
                    let w = 84.0 - w * 0.6;
                    o.m(0.0, top)
                        .q(w * 0.35, hem - h * 0.35, w, hem - 8.0)
                        .q(w * 1.02, hem + 5.0, w * 0.8, hem + 3.0)
                        .q(0.0, hem + 10.0, -w * 0.8, hem + 3.0)
                        .q(-w * 1.02, hem + 5.0, -w, hem - 8.0)
                        .q(-w * 0.35, hem - h * 0.35, 0.0, top)
                        .z()
                }),
            ),
            bush: s.add(o().slab([-70.0, -34.0, 70.0, 6.0], 16.0).circles(&[
                [-46.0, -30.0, 30.0],
                [-6.0, -48.0, 38.0],
                [40.0, -34.0, 34.0],
            ])),
            tuft: s.add(o().blades(&[
                [-13.0, 20.0, -9.0, 4.0],
                [-5.0, 32.0, -4.0, 4.5],
                [4.0, 28.0, 5.0, 4.5],
                [12.0, 18.0, 10.0, 4.0],
            ])),
            reeds: s.add(
                [
                    [-52.0, -2.3, 92.0],
                    [-30.0, -1.95, 122.0],
                    [-8.0, -1.62, 138.0],
                    [16.0, -1.28, 128.0],
                    [38.0, -0.92, 104.0],
                    [56.0, -0.6, 78.0],
                ]
                .iter()
                .fold(o(), |o, &[x, turn, long]| {
                    o.leaf(Affine::ID.at(x, 0.0).turn(turn), long, 0.34 * long)
                }),
            ),
            fruit: s.add(
                o().m(1.0, 0.0)
                    .c([1.0, 0.62], [0.62, 1.0], [0.0, 1.0])
                    .c([-0.62, 1.0], [-1.0, 0.62], [-1.0, 0.0])
                    .c([-1.0, -0.6], [-0.66, -0.98], [-0.2, -0.98])
                    .q(0.0, -0.9, 0.2, -0.98)
                    .c([0.66, -0.98], [1.0, -0.6], [1.0, 0.0])
                    .z(),
            ),
            boot: s.add(
                o().slab([-12.0, -20.0, 12.0, 4.0], 7.0)
                    .slab([-14.0, -6.0, 24.0, 8.0], 7.0)
                    .circle([12.0, -3.0, 11.0]),
            ),
            scarf: s.add(
                o().m(-74.0, -42.0)
                    .q(0.0, -10.0, 74.0, -42.0)
                    .l(74.0, -22.0)
                    .q(0.0, 12.0, -74.0, -22.0)
                    .z(),
            ),
            mouth: s.add(
                o().m(-10.0, 0.0)
                    .q(0.0, 3.0, 10.0, 0.0)
                    .c([10.0, 9.0], [6.0, 14.0], [0.0, 14.0])
                    .c([-6.0, 14.0], [-10.0, 9.0], [-10.0, 0.0])
                    .z(),
            ),
            beak: s.add(
                o().m(0.0, -7.0)
                    .q(9.0, -7.0, 16.0, 0.0)
                    .q(9.0, 7.0, 0.0, 7.0)
                    .q(-3.0, 0.0, 0.0, -7.0)
                    .z(),
            ),
            wing: s.add(
                o().oval(Affine::ID.turn(-0.9).at(19.0, 0.0).scale(19.0, 13.0))
                    .oval(Affine::ID.turn(0.55).at(14.0, 0.0).scale(14.0, 9.0)),
            ),
            wing_marks: s.add(
                o().oval(Affine::ID.turn(-0.9).at(23.0, 0.0).scale(8.0, 6.0))
                    .oval(Affine::ID.turn(0.55).at(17.0, 0.0).scale(5.0, 3.5)),
            ),
            sails: s.add((0..4).fold(o(), sail)),
            cloth: s.add((0..4).fold(o(), cloth)),
            snail: s.add(
                o().m(-44.0, 0.0)
                    .q(-26.0, -12.0, 4.0, -12.0)
                    .c([22.0, -12.0], [20.0, -40.0], [36.0, -40.0])
                    .c([52.0, -40.0], [52.0, -20.0], [44.0, -10.0])
                    .q(38.0, 0.0, 26.0, 0.0)
                    .z(),
            ),
            spiral: s.add(spiral()),
            balloon: s.add(
                o().m(0.0, -78.0)
                    .c([46.0, -78.0], [72.0, -44.0], [72.0, -8.0])
                    .c([72.0, 34.0], [34.0, 58.0], [20.0, 84.0])
                    .l(-20.0, 84.0)
                    .c([-34.0, 58.0], [-72.0, 34.0], [-72.0, -8.0])
                    .c([-72.0, -44.0], [-46.0, -78.0], [0.0, -78.0])
                    .z(),
            ),
            gores: s.add([-1.0, 1.0].iter().fold(o(), |o, &side| {
                // Every second gore: the middle one's halves, and the outer.
                let x = |v: f64| side * v;
                let half = [[0.0, 16.0], [44.0, 90.0]];
                half.iter().fold(o, |o, &[a, b]| {
                    let (a, b) = if side < 0.0 {
                        (x(b), x(a))
                    } else {
                        (x(a), x(b))
                    };
                    o.m(a * 0.1, -80.0)
                        .l(b * 0.1, -80.0)
                        .c([b, -60.0], [b * 1.1, 20.0], [b * 0.24, 86.0])
                        .l(a * 0.24, 86.0)
                        .c([a * 1.1, 20.0], [a, -60.0], [a * 0.1, -80.0])
                        .z()
                })
            })),
        }
    }
}

/// The polygon of `corners`.
fn poly(o: Outline, corners: &[[f64; 2]]) -> Outline {
    let [x, y] = corners[0];
    corners[1..]
        .iter()
        .fold(o.m(x, y), |o, &[x, y]| o.l(x, y))
        .z()
}

/// Two turns of a line that thins towards the middle, within a circle of
/// radius 1: out along one side and back along the other.
fn spiral() -> Outline {
    const STEPS: usize = 40;
    let at = |i: usize, side: f64| {
        let u = i as f64 / STEPS as f64;
        let r = 0.84 - 0.72 * u + side * (0.085 - 0.04 * u);
        let (sin, cos) = (0.6 + 2.1 * std::f64::consts::TAU * u).sin_cos();
        [r * cos, r * sin]
    };
    let outer = (0..=STEPS).map(|i| at(i, 1.0));
    let inner = (0..=STEPS).rev().map(|i| at(i, -1.0));
    poly(Outline::new(), &outer.chain(inner).collect::<Vec<_>>())
}

/// The sky's band `i`, `width` wide: what is below its wavy upper edge.
pub fn sky(s: &mut Shapes, d: &mut Drawing, i: usize, width: f64) {
    let y = if i == 0 { -40.0 } else { 88.0 * i as f64 - 6.0 };
    let phase = 2.4 * i as f64;
    let band = Outline::new().below(width, 96.0, 1100.0, |x| {
        y + 13.0 * (x / 210.0 + phase).sin() + 8.0 * (x / 97.0 + 1.7 * phase).sin()
    });
    let band = s.add(band);
    d.fill(band, Affine::ID, SKY[i]);
}

/// The sun's face, its middle at the origin.
pub fn sun(k: &Kit, d: &mut Drawing) {
    let at = Affine::ID;
    d.fill(k.dot, at.scale(92.0, 92.0), rgb(0xff_dc7e));
    d.fill(k.dot, at.scale(84.0, 84.0), rgb(0xff_ea9f));
    d.faint(k.dot, at.at(-22.0, -28.0).scale(44.0, 38.0), CREAM, 90);
    let eye = |x: f64| at.at(x, 0.0).scale(1.0, 1.1);
    d.fill(k.smile, eye(-28.0), rgb(0xc9_7f4e));
    d.fill(k.smile, eye(28.0), rgb(0xc9_7f4e));
    d.fill(k.smile, at.at(0.0, 20.0).scale(1.0, 1.0), rgb(0xc9_7f4e));
    for x in [-46.0, 46.0] {
        d.faint(k.dot, at.at(x, 20.0).scale(13.0, 9.0), BLUSH, 120);
    }
}

/// A cloud of kind `kind`, `sleepy` with a face, seen through haze as its
/// opacity says.
pub fn cloud(k: &Kit, d: &mut Drawing, kind: usize, sleepy: bool, opacity: u8) {
    let at = Affine::ID;
    let shape = k.clouds[kind];
    if opacity < 255 {
        d.group(opacity);
    }
    d.toned(shape, at, CLOUD, [-5.0, -15.0]);
    if sleepy {
        let face = at.at(-10.0, -84.0);
        let ink = rgb(0x7d_8fb3);
        d.fill(k.smile, face.at(-24.0, 0.0), ink);
        d.fill(k.smile, face.at(24.0, 0.0), ink);
        d.fill(k.dot, face.at(0.0, 16.0).scale(4.0, 5.0), ink);
        for x in [-42.0, 42.0] {
            d.faint(k.dot, face.at(x, 14.0).scale(11.0, 7.0), BLUSH, 100);
        }
    }
    if opacity < 255 {
        d.end();
    }
}

/// A balloon, its middle at the origin.
pub fn balloon(k: &Kit, d: &mut Drawing) {
    let at = Affine::ID;
    for x in [-16.0, 12.0] {
        d.fill(k.unit, at.at(x, 82.0).scale(3.0, 34.0), WOOD[0]);
    }
    d.fill(k.balloon, at, rgb(0xf5_8b86));
    d.inside(k.balloon, at);
    d.fill(k.gores, at, rgb(0xff_efd6));
    d.faint(
        k.dot,
        at.at(34.0, 40.0).scale(70.0, 92.0),
        rgb(0xb8_5c86),
        46,
    );
    d.faint(k.dot, at.at(-30.0, -34.0).scale(17.0, 26.0), CREAM, 120);
    d.end();
    d.fill(k.unit, at.at(-20.0, 112.0).scale(40.0, 26.0), WOOD[1]);
    d.fill(k.unit, at.at(-23.0, 109.0).scale(46.0, 7.0), WOOD[0]);
}

/// A mountain `h` high, `a` to either side, with snow on it.
pub fn mountain(s: &mut Shapes, d: &mut Drawing, a: f64, h: f64) {
    let rock = s.add(Outline::new().bell(a, h, 330.0));
    let snow = s.add(Outline::new().fringe(1.2 * a, 0.2 * h, 0.15 * a, 0.055 * h));
    let at = Affine::ID;
    d.fill(rock, at, rgb(0xa9_bfe4));
    d.inside(rock, at);
    d.fill(rock, at.at(-0.16 * a, 0.02 * h), rgb(0xbc_cfed));
    d.fill(snow, at.at(-0.6 * a, -1.02 * h), rgb(0xf4_f8ff));
    d.end();
}

/// A hill `h` high, `a` to either side, in the tones `[side, middle,
/// sunlit]`, with `spots` pale patches.
pub fn hill(
    s: &mut Shapes,
    k: &Kit,
    d: &mut Drawing,
    [a, h]: [f64; 2],
    tones: [Color; 3],
    spots: usize,
) {
    let shape = s.add(Outline::new().bell(a, h, 420.0));
    let at = Affine::ID;
    d.toned(shape, at, tones, [-0.05 * a, 0.055 * h]);
    if spots > 0 {
        d.inside(shape, at);
        for i in 0..spots {
            let u = (i as f64 + 0.5) / spots as f64 - 0.5;
            let y = -h * (0.62 - 1.1 * u * u - 0.24 * (i % 2) as f64);
            let r = 0.05 * h * (1.4 - (i % 3) as f64 * 0.3);
            d.faint(k.dot, at.at(a * u, y).scale(1.9 * r, r), tones[2], 210);
        }
        d.end();
    }
}

/// A round tree of kind `kind`, about 235 high.
pub fn tree(k: &Kit, d: &mut Drawing, kind: usize, tones: [Color; 3]) {
    let at = Affine::ID;
    d.fill(k.trunk, at, WOOD[0]);
    d.inside(k.trunk, at);
    d.fill(k.trunk, at.at(-6.0, 0.0), WOOD[1]);
    d.end();
    let crown = k.crowns[kind];
    d.toned(crown, at, tones, [-9.0, -13.0]);
    // Lighter leaves, and fruit or petals.
    let bits: [[f64; 3]; 5] = [
        [-30.0, -196.0, 8.0],
        [16.0, -214.0, 6.0],
        [28.0, -158.0, 8.0],
        [-34.0, -142.0, 6.0],
        [-2.0, -174.0, 7.0],
    ];
    for [x, y, r] in bits {
        d.faint(k.dot, at.at(x, y).scale(1.5 * r, r), CREAM, 100);
    }
}

/// A pine, about 230 high.
pub fn pine(k: &Kit, d: &mut Drawing, tones: [Color; 3]) {
    let at = Affine::ID;
    d.fill(k.unit, at.at(-8.0, -40.0).scale(16.0, 44.0), WOOD[0]);
    d.toned(k.pine, at, tones, [-11.0, -5.0]);
}

/// A bush, about 80 high, with berries of `berry`.
pub fn bush(k: &Kit, d: &mut Drawing, tones: [Color; 3], berry: Color) {
    let at = Affine::ID;
    d.toned(k.bush, at, tones, [-6.0, -9.0]);
    let berries = [
        [-44.0, -36.0],
        [-14.0, -58.0],
        [10.0, -28.0],
        [38.0, -46.0],
        [-26.0, -16.0],
        [48.0, -18.0],
    ];
    for [x, y] in berries {
        d.fill(k.dot, at.at(x, y).scale(6.5, 6.5), berry);
        d.faint(k.dot, at.at(x - 2.0, y - 2.0).scale(2.0, 2.0), CREAM, 200);
    }
}

/// A house with a round door, about 190 high, its chimney's mouth at
/// [`CHIMNEY`].
pub fn house(s: &mut Shapes, k: &Kit, d: &mut Drawing) {
    let at = Affine::ID;
    let o = Outline::new;
    let wall = s.add(o().slab([-72.0, -104.0, 72.0, 10.0], 10.0));
    let roof = s.add(
        o().m(-94.0, -92.0)
            .q(-84.0, -108.0, -50.0, -160.0)
            .q(-40.0, -176.0, -22.0, -176.0)
            .l(22.0, -176.0)
            .q(40.0, -176.0, 50.0, -160.0)
            .q(84.0, -108.0, 94.0, -92.0)
            .q(96.0, -82.0, 84.0, -82.0)
            .l(-84.0, -82.0)
            .q(-96.0, -82.0, -94.0, -92.0)
            .z(),
    );
    let tiles = s.add(o().fringe(216.0, 14.0, 18.0, 8.0));
    let door = s.add(o().slab([-20.0, -62.0, 20.0, 24.0], 20.0));
    let chimney = s.add(o().slab([34.0, -206.0, 60.0, -140.0], 5.0));
    d.fill(chimney, at, rgb(0xc9_8a72));
    d.fill(
        k.unit,
        at.at(30.0, -210.0).scale(34.0, 11.0),
        rgb(0xb1_7360),
    );
    d.fill(wall, at, rgb(0xec_d5b4));
    d.inside(wall, at);
    d.fill(wall, at.at(-16.0, 0.0), rgb(0xff_f1d8));
    d.end();
    d.fill(roof, at, ROOF[0]);
    d.inside(roof, at);
    for (i, y) in [-96.0, -122.0, -148.0, -176.0].into_iter().enumerate() {
        let x = -108.0 - 9.0 * (i % 2) as f64;
        d.fill(tiles, at.at(x, y), ROOF[1 + i % 2]);
    }
    d.end();
    d.inside(wall, at);
    d.fill(door, at, rgb(0x5a_a7a0));
    d.end();
    d.fill(k.dot, at.at(11.0, -20.0).scale(3.5, 3.5), rgb(0xff_e08a));
    for x in [-46.0, 46.0] {
        d.fill(k.dot, at.at(x, -52.0).scale(16.0, 16.0), WOOD[1]);
        d.fill(k.dot, at.at(x, -52.0).scale(12.0, 12.0), rgb(0xff_e9a3));
        d.fill(k.unit, at.at(x - 1.5, -64.0).scale(3.0, 24.0), WOOD[1]);
        d.fill(k.unit, at.at(x - 12.0, -53.5).scale(24.0, 3.0), WOOD[1]);
    }
}

/// Where a [`house`]'s smoke comes from.
pub const CHIMNEY: [f64; 2] = [47.0, -212.0];

/// A windmill's tower, about 170 high, its axle at [`AXLE`].
pub fn windmill(s: &mut Shapes, k: &Kit, d: &mut Drawing) {
    let at = Affine::ID;
    let o = Outline::new;
    let tower = s.add(
        o().m(-46.0, 8.0)
            .l(-28.0, -128.0)
            .l(28.0, -128.0)
            .l(46.0, 8.0)
            .z(),
    );
    let cap = s.add(
        o().m(-37.0, -122.0)
            .c([-37.0, -156.0], [-20.0, -170.0], [0.0, -170.0])
            .c([20.0, -170.0], [37.0, -156.0], [37.0, -122.0])
            .z(),
    );
    let door = s.add(o().slab([-13.0, -40.0, 13.0, 20.0], 13.0));
    d.fill(tower, at, rgb(0xe7_d2b6));
    d.inside(tower, at);
    d.fill(tower, at.at(-13.0, 0.0), rgb(0xff_f3de));
    d.fill(door, at, WOOD[1]);
    d.end();
    d.toned(cap, at, ROOF, [-7.0, -4.0]);
    d.fill(k.dot, at.at(0.0, -78.0).scale(9.0, 9.0), rgb(0x86_c5dd));
}

/// The axle of a [`windmill`]'s sails.
pub const AXLE: [f64; 2] = [0.0, -128.0];

/// A piece of fence 120 long.
pub fn fence(s: &mut Shapes, d: &mut Drawing) {
    let o = Outline::new;
    let rails = s.add(
        o().slab([-4.0, -44.0, 124.0, -34.0], 4.0)
            .slab([-4.0, -24.0, 124.0, -14.0], 4.0),
    );
    let posts = s.add((0..3).fold(o(), |o, i| {
        let x = 20.0 + 40.0 * f64::from(i);
        o.m(x - 8.0, 6.0)
            .l(x - 8.0, -50.0)
            .q(x, -64.0, x + 8.0, -50.0)
            .l(x + 8.0, 6.0)
            .z()
    }));
    d.fill(rails, Affine::ID, rgb(0xe3_cfb2));
    d.fill(posts, Affine::ID, CREAM);
}

/// A mushroom, about 70 high; with a face if `awake`.
pub fn mushroom(s: &mut Shapes, k: &Kit, d: &mut Drawing, awake: bool) {
    let at = Affine::ID;
    let o = Outline::new;
    let stem = s.add(
        o().m(-13.0, -36.0)
            .q(-13.0, -14.0, -19.0, -2.0)
            .q(-18.0, 5.0, 0.0, 5.0)
            .q(18.0, 5.0, 19.0, -2.0)
            .q(13.0, -14.0, 13.0, -36.0)
            .z(),
    );
    let cap = s.add(
        o().m(-42.0, -36.0)
            .c([-42.0, -64.0], [-22.0, -80.0], [0.0, -80.0])
            .c([22.0, -80.0], [42.0, -64.0], [42.0, -36.0])
            .c([42.0, -26.0], [-42.0, -26.0], [-42.0, -36.0])
            .z(),
    );
    d.fill(stem, at, rgb(0xfb_ead2));
    d.toned(cap, at, ROOF, [-5.0, -6.0]);
    d.inside(cap, at);
    for [x, y, r] in [
        [-20.0, -56.0, 8.0],
        [6.0, -66.0, 9.0],
        [25.0, -48.0, 6.5],
        [-38.0, -40.0, 6.0],
        [2.0, -42.0, 5.0],
    ] {
        d.fill(k.dot, at.at(x, y).scale(r, 0.85 * r), CREAM);
    }
    d.end();
    if awake {
        for x in [-6.0, 6.0] {
            d.fill(k.dot, at.at(x, -17.0).scale(2.4, 3.2), INK);
        }
        d.fill(k.smile, at.at(0.0, -11.0).scale(0.28, 0.3), INK);
        for x in [-11.0, 11.0] {
            d.faint(k.dot, at.at(x, -11.0).scale(3.2, 2.2), BLUSH, 150);
        }
    }
}

/// A tuft of grass, about 30 high.
pub fn tuft(k: &Kit, d: &mut Drawing) {
    d.fill(k.tuft, Affine::ID.at(4.0, 0.0), GRASS[0]);
    d.fill(k.tuft, Affine::ID.scale(0.8, 0.85), GRASS[2]);
}

/// Broad leaves in front of everything, about 140 high.
pub fn reeds(k: &Kit, d: &mut Drawing) {
    d.fill(k.reeds, Affine::ID.at(10.0, 6.0), rgb(0x3a_9a5f));
    d.fill(k.reeds, Affine::ID.scale(-0.84, 0.76), rgb(0x55_b573));
}

/// Ground piece `kind`: soil [`GROUND_PIECE`] wide and 210 deep from y = 0,
/// for [`grass`] to go on. It reaches a few units past either end.
pub fn soil(s: &mut Shapes, k: &Kit, d: &mut Drawing, kind: usize) {
    let at = Affine::ID;
    let w = GROUND_PIECE;
    let deep = s.add(Outline::new().below(w + 10.0, 25.0, 210.0, |x| {
        120.0 + 13.0 * ((x - 5.0) * std::f64::consts::TAU / w).cos()
    }));
    d.fill(k.unit, at.at(-3.0, 4.0).scale(w + 6.0, 206.0), SOIL[1]);
    // Wider than the light soil, whose soft ends it covers.
    d.fill(deep, at.at(-5.0, 0.0), SOIL[0]);
    // A pebble is an oval with a light on it.
    let pebbles: [&[[f64; 3]]; GROUNDS] = [
        &[[58.0, 74.0, 13.0], [84.0, 82.0, 7.0], [176.0, 60.0, 9.0]],
        &[[120.0, 80.0, 10.0], [206.0, 70.0, 6.0]],
        &[[34.0, 64.0, 7.0], [146.0, 84.0, 14.0], [168.0, 74.0, 8.0]],
    ];
    for &[x, y, r] in pebbles[kind] {
        d.fill(k.dot, at.at(x, y).scale(1.35 * r, r), SOIL[2]);
        let light = at.at(x - 0.35 * r, y - 0.35 * r).scale(0.6 * r, 0.35 * r);
        d.faint(k.dot, light, CREAM, 150);
    }
    for i in 0..3 {
        let x = 40.0 + 72.0 * f64::from(i) + 9.0 * kind as f64;
        let y = 158.0 + 14.0 * f64::from((i + kind as i32) % 2);
        d.fill(k.dot, at.at(x, y).scale(9.0, 6.0), rgb(0xb3_7446));
    }
}

/// The grass on a piece of ground, its top on y = 0.
pub fn grass(s: &mut Shapes, k: &Kit, d: &mut Drawing) {
    turf(s, k, d, -1.0, GROUND_PIECE + 2.0, GROUND_PIECE);
}

/// The grass of a top `width` wide from `x`, its scallops filling `whole`.
fn turf(s: &mut Shapes, k: &Kit, d: &mut Drawing, x: f64, width: f64, whole: f64) {
    let at = Affine::ID;
    let [fringe, short] =
        [TURF, TURF - 7.0].map(|h| s.add(Outline::new().fringe(whole, h, 20.0, 11.0)));
    let left = x + (width - whole) / 2.0;
    d.fill(fringe, at.at(left, 7.0), rgb(0xa8_6c42));
    d.fill(fringe, at.at(left, 0.0), GRASS[0]);
    d.fill(k.unit, at.at(x, 0.0).scale(width, TURF - 4.0), GRASS[1]);
    d.fill(short, at.at(left, 0.0), GRASS[1]);
    d.fill(k.unit, at.at(x, 0.0).scale(width, 7.0), GRASS[2]);
}

/// Floating platform `kind`, [`PLATFORMS`]' width, its top on y = 0 and its
/// left end at x = 0.
pub fn platform(s: &mut Shapes, k: &Kit, d: &mut Drawing, kind: usize) {
    let w = PLATFORMS[kind];
    let at = Affine::ID;
    let n = (w / 56.0) as usize;
    // Lumps of soil, the middle ones deepest.
    let lumps = (0..n).fold(
        Outline::new().slab([12.0, 6.0, w - 12.0, 48.0], 20.0),
        |o, i| {
            let u = (i as f64 + 0.5) / n as f64;
            let depth = 26.0 + 74.0 * u * (1.0 - u) + 7.0 * (i % 2) as f64;
            o.circle([12.0 + u * (w - 24.0), depth, 33.0])
        },
    );
    let lumps = s.add(lumps);
    d.toned(lumps, at, [SOIL[0], SOIL[1], SOIL[1]], [-3.0, -11.0]);
    for (x, y, r) in [(0.3, 46.0, 8.0), (0.44, 56.0, 5.0), (0.7, 48.0, 9.0)] {
        d.fill(k.dot, at.at(x * w, y).scale(1.35 * r, r), SOIL[2]);
    }
    let top = s.add(
        Outline::new()
            .slab([-6.0, -2.0, w + 6.0, TURF], 11.0)
            .oval(Affine::ID.at(0.0, 13.0).scale(9.0, 15.0))
            .oval(Affine::ID.at(w, 13.0).scale(9.0, 15.0)),
    );
    let [fringe, short] =
        [TURF, TURF - 7.0].map(|h| s.add(Outline::new().fringe(w, h, 20.0, 11.0)));
    let light = s.add(Outline::new().slab([0.0, 1.0, w, 8.0], 3.5));
    d.inside(lumps, at);
    d.fill(fringe, at.at(0.0, 8.0), rgb(0xa8_6c42));
    d.end();
    d.fill(fringe, at, GRASS[0]);
    d.fill(top, at, GRASS[1]);
    d.fill(short, at, GRASS[1]);
    d.fill(light, at, GRASS[2]);
}
