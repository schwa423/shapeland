// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The way through the meadow: where the ground's own layer has platforms
//! and coins, and how high the hero is at each place of it. A place is in
//! units from the lap's start, 0 to [`LAP`]; a height is above the ground.

use super::art::PLATFORMS;

/// The length of a lap, units: the ground's period.
pub const LAP: f64 = 7680.0;

/// A leap: from the place `x0` to `x1`, from the height `h0` to `h1`, a
/// parabola that rises `lift` over the line between them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Leap {
    /// Where it starts.
    pub x0: f64,
    /// Where it lands.
    pub x1: f64,
    /// The height it starts from.
    pub h0: f64,
    /// The height it lands on.
    pub h1: f64,
    /// Its rise over the middle of the line from start to landing.
    pub lift: f64,
}

const fn leap(x0: f64, x1: f64, h0: f64, h1: f64, lift: f64) -> Leap {
    Leap {
        x0,
        x1,
        h0,
        h1,
        lift,
    }
}

/// The lap's leaps, in order.
pub const LEAPS: [Leap; 12] = [
    leap(640.0, 900.0, 0.0, 0.0, 170.0),
    leap(1300.0, 1550.0, 0.0, 170.0, 150.0),
    leap(1800.0, 2100.0, 170.0, 300.0, 130.0),
    leap(2270.0, 2570.0, 300.0, 190.0, 110.0),
    leap(2850.0, 3110.0, 190.0, 0.0, 100.0),
    leap(3480.0, 3760.0, 0.0, 0.0, 190.0),
    leap(4100.0, 4350.0, 0.0, 180.0, 150.0),
    leap(4620.0, 4930.0, 180.0, 320.0, 130.0),
    leap(5090.0, 5420.0, 320.0, 200.0, 120.0),
    leap(5690.0, 5960.0, 200.0, 0.0, 100.0),
    leap(6500.0, 6780.0, 0.0, 0.0, 180.0),
    leap(7060.0, 7320.0, 0.0, 0.0, 150.0),
];

/// The floating platforms: the place of the left end, the height of the
/// top, the kind.
pub const FLOATING: [(f64, f64, usize); 6] = [
    (1480.0, 170.0, 1),
    (2040.0, 300.0, 0),
    (2510.0, 190.0, 1),
    (4280.0, 180.0, 1),
    (4870.0, 320.0, 0),
    (5350.0, 200.0, 1),
];

/// The hero's height at the place `x`, and how steeply it changes there.
pub fn height(x: f64) -> [f64; 2] {
    let x = x.rem_euclid(LAP);
    for l in LEAPS {
        if x < l.x0 {
            return [l.h0, 0.0];
        }
        if x < l.x1 {
            let d = l.x1 - l.x0;
            let u = (x - l.x0) / d;
            return [
                l.h0 + (l.h1 - l.h0) * u + 4.0 * l.lift * u * (1.0 - u),
                (l.h1 - l.h0 + 4.0 * l.lift * (1.0 - 2.0 * u)) / d,
            ];
        }
    }
    [0.0; 2]
}

/// What a runner has under it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Footing {
    /// Firm ground: how far it is past its last landing, and how far before
    /// its next leap.
    Firm {
        /// Past the landing.
        since: f64,
        /// Before the leap.
        until: f64,
    },
    /// Nothing: how far it is past the leap's start.
    Air(f64),
}

/// What the hero has under it at the place `x`.
pub fn footing(x: f64) -> Footing {
    let x = x.rem_euclid(LAP);
    if let Some(l) = LEAPS.iter().find(|l| l.x0 <= x && x < l.x1) {
        return Footing::Air(x - l.x0);
    }
    let least = |v: [f64; 12]| v.into_iter().fold(LAP, f64::min);
    Footing::Firm {
        since: least(LEAPS.map(|l| (x - l.x1).rem_euclid(LAP))),
        until: least(LEAPS.map(|l| (l.x0 - x).rem_euclid(LAP))),
    }
}

/// The coins' places and heights: five along each leap where the hero's
/// middle goes, and rows on the ground and the platforms between them.
pub fn coins() -> Vec<[f64; 2]> {
    let middle = 66.0;
    let arcs = LEAPS.iter().flat_map(|l| {
        (0..5).map(|i| {
            let x = l.x0 + (l.x1 - l.x0) * (0.1 + 0.2 * f64::from(i));
            [x, height(x)[0] + middle]
        })
    });
    let rows = [
        (260.0, 4),
        (1590.0, 3),
        (2650.0, 3),
        (3920.0, 3),
        (4400.0, 3),
        (5480.0, 3),
        (6180.0, 5),
        (6870.0, 3),
        (7430.0, 3),
    ];
    let rows = rows.iter().flat_map(|&(x0, n)| {
        (0..n).map(move |i| {
            let x = x0 + 64.0 * f64::from(i);
            [x, height(x)[0] + middle]
        })
    });
    arcs.chain(rows).collect()
}

/// The place right of the left end of the platform `(x, _, kind)` to which
/// it reaches.
pub fn right_end((x, _, kind): (f64, f64, usize)) -> f64 {
    x + PLATFORMS[kind]
}
