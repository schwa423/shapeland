// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The projected shadow of the 2.5D plan (design/022, sections 3b and 3c):
//! predictions P5, P6 and P7. The references cast rays in three dimensions
//! and share no formula with the crate.

mod common;

use common::{Rng, cells, has, rect};
use shapeland_damage::PixelRect;
use shapeland_effects::{Cast, Light, Projection, Receiver, projected_damage};

/// Where the line from (`from`, height `h0`) through (`through`, height
/// `h1`) meets the plane at height `h2`.
fn ray(from: [f64; 2], h0: f64, through: [f64; 2], h1: f64, h2: f64) -> [f64; 2] {
    let t = (h0 - h2) / (h0 - h1);
    [0, 1].map(|i| from[i] + t * (through[i] - from[i]))
}

fn near(a: [f64; 2], b: [f64; 2], size: f64) -> bool {
    (0..2).all(|i| (a[i] - b[i]).abs() <= 1e-9 * size)
}

struct Planes {
    light: Light,
    caster: f64,
    receiver: f64,
}

fn random_planes(rng: &mut Rng) -> Planes {
    let receiver = rng.real(-50.0, 100.0);
    let caster = receiver + rng.real(0.1, 200.0);
    Planes {
        light: Light {
            at: [rng.real(-2000.0, 2000.0), rng.real(-2000.0, 2000.0)],
            height: caster + rng.real(1.0, 1000.0),
        },
        caster,
        receiver,
    }
}

/// By example: a light at height 100 over (10, 20), a caster at 50, the
/// ground at 0: twice the size, away from the point under the light.
///
/// Mutations: (L − h_c) / (L − h_r); s − 1 for 1 − s; the heights exchanged.
#[test]
#[ignore = "e4"]
fn a_shadow_by_hand() {
    let light = Light {
        at: [10.0, 20.0],
        height: 100.0,
    };
    let p = Projection::new(light, 50.0, 0.0).expect("receiver < caster < light");
    assert_eq!((p.scale, p.about), (2.0, [10.0, 20.0]));
    assert_eq!(p.point([10.0, 20.0]), [10.0, 20.0]);
    assert_eq!(p.point([30.0, 10.0]), [50.0, 0.0]);
    assert_eq!(p.bounds([30.0, 10.0, 40.0, 60.0]), [50.0, 0.0, 70.0, 100.0]);
    assert_eq!(p.light_moved([3.0, -4.0]), [-3.0, 4.0]);
    assert_eq!(p.caster_moved([3.0, -4.0]), [6.0, -8.0]);
    assert_eq!(p.penumbra(8.0), 8.0);
    // A lower caster has a tighter shadow: s = 100 / 80.
    let low = Projection::new(light, 20.0, 0.0).expect("receiver < caster < light");
    assert_eq!((low.scale, low.penumbra(8.0)), (1.25, 2.0));
}

/// Nothing lands on a plane that is not below the caster, nor from a light
/// that is not above it.
///
/// Mutation: any one comparison left out, or `<=` for `<`.
#[test]
#[ignore = "e4"]
fn planes_out_of_order_have_no_shadow() {
    let light = Light {
        at: [0.0, 0.0],
        height: 100.0,
    };
    for (caster, receiver) in [(50.0, 50.0), (50.0, 60.0), (100.0, 0.0), (120.0, 0.0)] {
        assert_eq!(Projection::new(light, caster, receiver), None);
    }
    assert!(Projection::new(light, 99.0, 98.0).is_some());
}

/// P5: a projected point is where the ray from the light through it meets
/// the receiver; a sideways move of the light by Δ moves it by (1 − s)·Δ,
/// one of the caster by s·Δ.
///
/// Mutations: as in `a_shadow_by_hand`; the moves exchanged.
#[test]
#[ignore = "e4"]
fn p5_projection_is_ray_casting() {
    let mut rng = Rng::new(0x3b);
    for _ in 0..20_000 {
        let Planes {
            light,
            caster,
            receiver,
        } = random_planes(&mut rng);
        let p = Projection::new(light, caster, receiver).expect("planes in order");
        let point = [rng.real(-2000.0, 2000.0), rng.real(-2000.0, 2000.0)];
        let by = [rng.real(-300.0, 300.0), rng.real(-300.0, 300.0)];
        let cast = |at: [f64; 2], point| ray(at, light.height, point, caster, receiver);
        let lands = cast(light.at, point);
        let plus = |a: [f64; 2], b: [f64; 2]| [a[0] + b[0], a[1] + b[1]];
        // The rays' own rounding grows with the scale.
        let size = 10_000.0 * p.scale;
        assert!(near(p.point(point), lands, size));

        let light_moved = cast(plus(light.at, by), point);
        assert!(near(plus(lands, p.light_moved(by)), light_moved, size));
        let caster_moved = cast(light.at, plus(point, by));
        assert!(near(plus(lands, p.caster_moved(by)), caster_moved, size));

        let far = plus(point, [by[0].abs(), by[1].abs()]);
        let landed = p.bounds([point[0], point[1], far[0], far[1]]);
        assert!(near([landed[0], landed[1]], lands, size));
        assert!(near([landed[2], landed[3]], cast(light.at, far), size));
    }
}

/// Section 3c's change of variable: the light point ℓ + a is hidden from q
/// by the caster's point p just where the sharp shadow of p is q + k·a.
///
/// Mutations: q − k·a; k = s.
#[test]
#[ignore = "e4"]
fn hiding_is_a_look_at_the_sharp_shadow() {
    let mut rng = Rng::new(0x3c);
    for _ in 0..20_000 {
        let Planes {
            light,
            caster,
            receiver,
        } = random_planes(&mut rng);
        let p = Projection::new(light, caster, receiver).expect("planes in order");
        let q = [rng.real(-2000.0, 2000.0), rng.real(-2000.0, 2000.0)];
        let a = [rng.real(-40.0, 40.0), rng.real(-40.0, 40.0)];
        // The caster's point on the line from q to the light's point.
        let from = [light.at[0] + a[0], light.at[1] + a[1]];
        let hiding = ray(q, receiver, from, light.height, caster);
        let sharp = ray(light.at, light.height, hiding, caster, receiver);
        assert!(near(p.hides(q, a), sharp, 10_000.0 * p.scale));
    }
}

fn random_cast(rng: &mut Rng) -> Cast {
    let (x, y) = (rng.real(-50.0, 150.0), rng.real(-50.0, 150.0));
    Cast {
        light: Light {
            at: [rng.real(-100.0, 200.0), rng.real(-100.0, 200.0)],
            height: rng.real(120.0, 400.0),
        },
        height: rng.real(20.0, 100.0),
        bounds: [x, y, x + rng.real(1.0, 60.0), y + rng.real(1.0, 60.0)],
    }
}

/// The landing's pixels on a receiver, by rays through the corners.
fn landing(cast: &Cast, receiver: &Receiver) -> PixelRect {
    if receiver.height >= cast.height {
        return PixelRect::EMPTY;
    }
    let [x0, y0, x1, y1] = cast.bounds;
    let corner = |p| {
        ray(
            cast.light.at,
            cast.light.height,
            p,
            cast.height,
            receiver.height,
        )
    };
    let (a, b) = (corner([x0, y0]), corner([x1, y1]));
    let clamp = |v: f64| v.clamp(-1e6, 1e6) as i32;
    rect(
        clamp(a[0].floor()),
        clamp(a[1].floor()),
        clamp(b[0].ceil()),
        clamp(b[1].ceil()),
    )
    .intersection(receiver.bounds)
}

fn rounded_out(b: [f64; 4]) -> PixelRect {
    rect(
        b[0].floor() as i32,
        b[1].floor() as i32,
        b[2].ceil() as i32,
        b[3].ceil() as i32,
    )
}

/// The damage is the old landing and the new, cut to every receiver below,
/// and the caster's own bounds only if the caster changed.
///
/// Mutations: the old landing left out; a receiver above the caster
/// damaged; the caster damaged by its light; the landing not cut.
#[test]
#[ignore = "e4"]
fn a_moving_light_or_caster_damages_both_landings() {
    let mut rng = Rng::new(0x3d);
    for case in 0..300 {
        let old = random_cast(&mut rng);
        let mut new = old;
        match case % 4 {
            0 => new.light = random_cast(&mut rng).light,
            1 => new.bounds = random_cast(&mut rng).bounds,
            2 => new.height = random_cast(&mut rng).height,
            _ => new = random_cast(&mut rng),
        }
        let receivers: Vec<Receiver> = (0..3)
            .map(|_| Receiver {
                height: rng.real(-10.0, 110.0),
                bounds: rng.rect_in(rect(-60, -60, 160, 160)),
            })
            .collect();
        let damage = projected_damage(&old, &new, &receivers);
        assert!(damage.iter().all(|r| !r.is_empty()), "case {case}");
        let mut expected: Vec<PixelRect> = receivers
            .iter()
            .flat_map(|r| [landing(&old, r), landing(&new, r)])
            .collect();
        if case % 4 != 0 {
            expected.extend([rounded_out(old.bounds), rounded_out(new.bounds)]);
        }
        for c in cells(rect(-61, -61, 215, 215)) {
            assert_eq!(
                damage.iter().any(|r| has(*r, c)),
                expected.iter().any(|r| has(*r, c)),
                "case {case} at {c:?}"
            );
        }
        assert!(projected_damage(&old, &old, &receivers).is_empty());
    }
}

/// s has no limit as the caster nears the light: the damage is still a rect
/// inside the receiver.
///
/// Mutation: a limit put on s; the landing in integers before it is cut.
#[test]
#[ignore = "e4"]
fn a_caster_just_under_the_light() {
    let old = Cast {
        light: Light {
            at: [50.0, 50.0],
            height: 100.0,
        },
        height: 100.0 - 1e-12,
        bounds: [40.0, 45.0, 60.0, 80.0],
    };
    let new = Cast {
        light: Light {
            at: [51.0, 50.0],
            ..old.light
        },
        ..old
    };
    let receiver = Receiver {
        height: 0.0,
        bounds: rect(0, 0, 100, 100),
    };
    let damage = projected_damage(&old, &new, &[receiver]);
    assert!(!damage.is_empty());
    for r in &damage {
        assert!(receiver.bounds.contains(*r), "{r:?}");
    }
    // The outline holds the point under the light: all is in its shadow.
    for c in cells(receiver.bounds) {
        assert!(damage.iter().any(|r| has(*r, c)), "{c:?}");
    }
}

// P6 and P7: a square light, casters of disjoint rects, pixels averaged.
//
// A pixel's value is its mean, as a mask's coverage is. The bound of
// 2/255 depends on it, and on few edges: at one point of a straight edge, 32
// lights in a row give the fraction seen to 1/64, which is 4/255, and the
// error adds up over the edges in one penumbra. So the pixels are averaged
// exactly, and a plane has at most two casters.

/// The length of `lo..hi` inside a..b.
fn overlap(lo: f64, hi: f64, a: f64, b: f64) -> f64 {
    (hi.min(b) - lo.max(a)).max(0.0)
}

/// The mean over a of size `width`, centred on `mid`, of the part of pixel
/// `at` that lo..hi covers when looked at from a further on: section 3c's
/// average on one axis. The integrand is linear between the places where an
/// end of the pixel meets an end of lo..hi, so the trapezoids are exact.
fn soft(at: f64, lo: f64, hi: f64, mid: f64, width: f64) -> f64 {
    let (from, to) = (mid - width / 2.0, mid + width / 2.0);
    let mut stops = vec![from, to];
    for edge in [lo, hi] {
        stops.extend([edge - at, edge - at - 1.0].map(|s| s.clamp(from, to)));
    }
    stops.sort_by(f64::total_cmp);
    let value = |a: f64| overlap(at + a, at + a + 1.0, lo, hi);
    let whole: f64 = stops
        .windows(2)
        .map(|w| (w[1] - w[0]) * (value(w[0]) + value(w[1])) / 2.0)
        .sum();
    whole / width
}

/// A square light: its side and where its middle is from ℓ.
#[derive(Clone, Copy, Debug)]
struct Square {
    side: f64,
    middle: [f64; 2],
}

/// The hidden fraction of the light at a pixel, by section 3c: the sharp
/// shadow the crate projects, averaged over the light's shape scaled as
/// `Projection::hides` says.
fn averaged(p: &Projection, casters: &[[f64; 4]], light: Square, c: (i32, i32)) -> f64 {
    // k·a, from the crate, for the light's middle and its corner.
    let half = light.side / 2.0;
    let mid = p.hides([0.0, 0.0], light.middle);
    let corner = p.hides([0.0, 0.0], light.middle.map(|v| v + half));
    casters
        .iter()
        .map(|b| {
            let s = p.bounds(*b);
            let on = |i: usize, at: i32| {
                let width = 2.0 * (corner[i] - mid[i]).abs();
                soft(f64::from(at), s[i], s[i + 2], mid[i], width)
            };
            on(0, c.0) * on(1, c.1)
        })
        .sum()
}

/// The hidden fraction of 32 × 32 point lights at every pixel of `VIEW`, for
/// casters on one plane or on two: from each light, rays through the
/// casters' corners, and the part of the pixel that any shadow covers.
///
/// Casters of one plane are disjoint, so that part is the sum over the
/// shadows less that over the crossings of one plane's with the other's.
/// Each of these is a box whose sides along x depend on the light's place
/// along x alone, so the mean over the lights is a product of two.
fn sampled(at: Light, light: Square, planes: &[(f64, Vec<[f64; 4]>)], receiver: f64) -> Vec<f64> {
    // The mean part of each pixel, along one axis, in all of `casters`.
    let along = |axis: usize, casters: &[(f64, [f64; 4])]| -> Vec<f64> {
        let mut mean = vec![0.0; VIEW.width() as usize];
        for n in 0..32 {
            let place = light.side * ((f64::from(n) + 0.5) / 32.0 - 0.5);
            let from = [at.at[axis] + light.middle[axis] + place; 2];
            let (mut lo, mut hi) = (f64::NEG_INFINITY, f64::INFINITY);
            for (height, b) in casters {
                let ends = [b[axis], b[axis + 2]];
                let landed = ray(from, at.height, ends, *height, receiver);
                (lo, hi) = (lo.max(landed[0]), hi.min(landed[1]));
            }
            for (i, mean) in mean.iter_mut().enumerate() {
                *mean += overlap(lo, hi, i as f64, i as f64 + 1.0) / 32.0;
            }
        }
        mean
    };
    let mut hidden = vec![0.0; VIEW.area() as usize];
    let mut add = |sign: f64, casters: &[(f64, [f64; 4])]| {
        let (x, y) = (along(0, casters), along(1, casters));
        for (hidden, c) in hidden.iter_mut().zip(cells(VIEW)) {
            *hidden += sign * x[c.0 as usize] * y[c.1 as usize];
        }
    };
    assert!(planes.len() <= 2);
    for (i, (height, casters)) in planes.iter().enumerate() {
        for a in casters {
            add(1.0, &[(*height, *a)]);
            for (other, casters) in &planes[i + 1..] {
                for b in casters {
                    add(-1.0, &[(*height, *a), (*other, *b)]);
                }
            }
        }
    }
    hidden
}

/// One or two casters that do not overlap, near the middle of a view of 96.
fn random_casters(rng: &mut Rng) -> Vec<[f64; 4]> {
    let split = rng.real(30.0, 60.0);
    let (top, bottom) = (rng.real(10.0, 40.0), rng.real(45.0, 80.0));
    let mut casters = vec![[rng.real(0.0, 25.0), top, split, bottom]];
    if rng.one_in(2) {
        let gap = rng.pick(&[0.0, 0.5, 6.0]);
        casters.push([split + gap, top + 3.0, split + gap + 20.0, bottom + 9.0]);
    }
    casters
}

/// A light over the view whose penumbra under casters at `height` over the
/// ground is `penumbra` wide.
fn random_light(rng: &mut Rng, height: f64, penumbra: f64) -> (Light, Square) {
    let at = Light {
        at: [rng.real(30.0, 60.0), rng.real(30.0, 60.0)],
        height: rng.real(300.0, 600.0),
    };
    // Similar triangles through a caster's edge.
    let side = penumbra * (at.height - height) / height;
    let middle = [rng.real(-side, side), rng.real(-side, side)];
    (at, Square { side, middle })
}

const VIEW: PixelRect = PixelRect::new(0, 0, 96, 96);
const LEVEL: f64 = 1.0 / 255.0;

/// P6: for casters on one plane, the sharp shadow averaged over the scaled
/// light is what 32 × 32 point lights give, within 2/255. The light is not
/// centred on ℓ, so that a mirrored average fails.
///
/// Mutations: `hides` with k = s; its sign; `penumbra` likewise;
/// `Projection::scale` inverted.
#[test]
#[ignore = "e4"]
fn p6_one_caster_plane_is_exact() {
    let mut rng = Rng::new(0x36);
    for case in 0..24 {
        let casters = random_casters(&mut rng);
        let height = rng.real(20.0, 120.0);
        let width = rng.real(1.0, 32.0);
        let (at, light) = random_light(&mut rng, height, width);
        let p = Projection::new(at, height, 0.0).expect("planes in order");
        assert!((p.penumbra(light.side) - width).abs() < 1e-9 * width);
        let planes = [(height, casters.clone())];
        let reference = sampled(at, light, &planes, 0.0);
        for (c, reference) in cells(VIEW).zip(reference) {
            let found = averaged(&p, &casters, light, c);
            assert!(
                (found - reference).abs() < 2.0 * LEVEL,
                "case {case} at {c:?}: {found} for {reference}"
            );
        }
    }
}

/// P7: for two caster planes, the product of what each lets through is off
/// by at most a quarter, and exact where fewer than two penumbrae cover the
/// pixel. One case has the two outlines land on one line, where the product
/// is off by nearly the whole quarter.
///
/// Mutations: as for P6.
#[test]
#[ignore = "e4"]
fn p7_two_caster_planes_are_a_product() {
    let mut rng = Rng::new(0x37);
    let mut worst: f64 = 0.0;
    let mut both = 0;
    for case in 0..24 {
        let heights = [rng.real(20.0, 60.0), rng.real(61.0, 120.0)];
        // The higher plane has the wider penumbra.
        let width = rng.real(12.0, 32.0);
        let (at, light) = random_light(&mut rng, heights[1], width);
        let mut casters = [random_casters(&mut rng), random_casters(&mut rng)];
        if case == 0 {
            // Half planes whose edges land on x = 48, seen from the light's
            // middle.
            let from = [0, 1].map(|i| at.at[i] + light.middle[i]);
            casters = heights.map(|h| {
                let edge = ray(from, at.height, [48.0, 0.0], 0.0, h)[0];
                vec![[-5000.0, -5000.0, edge, 5000.0]]
            });
        }
        let planes = [
            (heights[0], casters[0].clone()),
            (heights[1], casters[1].clone()),
        ];
        let reference = sampled(at, light, &planes, 0.0);
        let p = heights.map(|h| Projection::new(at, h, 0.0).expect("planes in order"));
        for (c, reference) in cells(VIEW).zip(reference) {
            let hidden = [0, 1].map(|i| averaged(&p[i], &casters[i], light, c));
            let found = (1.0 - hidden[0]) * (1.0 - hidden[1]);
            let off = (found - (1.0 - reference)).abs();
            let partly = hidden
                .iter()
                .filter(|h| **h > 1e-12 && **h < 1.0 - 1e-12)
                .count();
            let bound = if partly == 2 { 66.0 } else { 2.0 };
            assert!(off < bound * LEVEL, "case {case} at {c:?}: off by {off}");
            both += usize::from(partly == 2);
            worst = worst.max(off);
        }
    }
    assert!(both > 1000, "only {both} pixels have two penumbrae");
    assert!(worst > 0.2, "the worst is {worst}");
}
