// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The meadow's tests: that a frame is its number's alone, that nothing
//! jumps where a layer or the lap begins again, that what is kept and what
//! is made is what the module says, and that `cpu` and `simd` draw the
//! same. How it looks is for the eye (`examples/meadow_stills.rs`).
//!
//! Mutations, run and restored (D-19): `moment` not clearing the marks; a
//! layer's wrap 3 px past its period; a copy partly past the left edge left
//! out; a chick's 112.4 steps a lap; a landing's stretch gone in a frame;
//! the last leap landing 40 up; a flower's distance not taken about the
//! lap; a platform moved; a frame's first raster kept.

use spinext_core::Target;
use spinext_core::TileSize;
use spinext_cpu::CpuRenderer;
use spinext_simd::SimdRenderer;

use super::play::Player;
use super::*;

const HD: SurfaceSize = SurfaceSize::new(1920, 1080);
const UHD: SurfaceSize = SurfaceSize::new(3840, 2160);
/// The demo's default window, whose scale (20/27) no length is whole in.
const WINDOW: SurfaceSize = SurfaceSize::new(1280, 800);

fn moment(m: &Meadow, f: u64) -> Moment {
    let mut out = Moment::default();
    m.moment(f, &mut out);
    out
}

/// A frame is the same whatever was drawn before it, and another meadow of
/// the size gives it too.
///
/// Catches: a moment that keeps what `out` held; a state between frames.
#[test]
fn a_frame_is_its_numbers_alone() {
    let (a, b) = (Meadow::new(WINDOW), Meadow::new(WINDOW));
    let mut out = Moment::default();
    for f in [7, 5_000, 0] {
        a.moment(f, &mut out);
        assert_eq!(out, moment(&b, f), "frame {f}");
    }
    assert_ne!(moment(&a, 0), moment(&a, 1));
}

/// Nothing pops where a layer begins again: from every frame to the next,
/// about each layer's first wrap, everything of the layer in view moves
/// left by the same pixels, and what comes or goes does so at the edges.
/// So it is at each of the units' sizes and the window's.
///
/// Catches: a wrap at another number of pixels than the copies' distance; a
/// copy left out at an edge.
#[test]
fn a_layer_repeats_without_a_jump() {
    for size in [HD, UHD, WINDOW] {
        let m = Meadow::new(size);
        for (l, layer) in m.layers.iter().enumerate() {
            let wrap = (1..).find(|&f| m.moved(l, f) < m.moved(l, f - 1)).unwrap();
            for f in wrap - 2..wrap + 2 {
                let step = (m.moved(l, f + 1) - m.moved(l, f)).rem_euclid(layer.period);
                assert!(step <= (layer.speed * m.scale).ceil() as i64);
                let step = step as i32;
                let w = size.width as i32;
                for (i, p) in layer.props.iter().enumerate() {
                    let reach = match p.what {
                        What::Sprite(s) => m.sprites[s].columns,
                        _ => [-50, 50],
                    };
                    let shows = |x: &i32| x + reach[1] > 0 && x + reach[0] < w;
                    let now: Vec<i32> = m.columns(l, f, p.x, reach).collect();
                    let next: Vec<i32> = m.columns(l, f + 1, p.x, reach).collect();
                    assert!(now.iter().chain(&next).all(shows), "layer {l} prop {i}");
                    // Those still in view after the step, and those already.
                    let kept: Vec<i32> = now.iter().map(|x| x - step).filter(shows).collect();
                    let were = |x: &i32| shows(&(x + step));
                    let old: Vec<i32> = next.iter().copied().filter(were).collect();
                    assert_eq!(kept, old, "{size:?} layer {l} prop {i} frame {f}");
                }
            }
        }
    }
}

/// The runners go on from one lap to the next: over the lap's last and
/// first frames, and at every other place, their height and their shape
/// change little from one frame to the next, and their steps go on in
/// whole turns. A flower beside the way comes nearer by a step a frame,
/// over the lap's end too.
///
/// Catches: leaps that do not end on the ground they started from; a
/// number of steps a lap that is not whole; a landing in one frame; a
/// flower that stands up as the hero's lap ends beside it.
#[test]
fn the_lap_closes() {
    let m = Meadow::new(HD);
    let laps = (LAP / RUN) as u64;
    assert_eq!(laps as f64 * RUN, LAP);
    let end = (1..).find(|&f| m.place(f) < m.place(f - 1)).unwrap();
    for f in end - 40..end + 40 {
        for x in [30.0, 7650.0] {
            assert_eq!(m.ahead(x, f + 1), m.ahead(x, f) - RUN, "{x} at {f}");
        }
    }
    for steps in [STEPS].into_iter().chain(CHICKS.map(|c| c.2)) {
        for f in 0..laps + 10 {
            let ((a, ya), (b, yb)) = (
                m.pose(m.place(f), steps, 1.0),
                m.pose(m.place(f + 1), steps, 1.0),
            );
            assert!((ya - yb).abs() < 10.0, "height at {f}: {ya} {yb}");
            assert!((a.tall - b.tall).abs() < 0.08, "tall at {f}: {a:?} {b:?}");
            let turned = (b.steps - a.steps).rem_euclid(1.0);
            assert!((turned - steps / laps as f64).abs() < 1e-9, "steps at {f}");
        }
    }
}

/// Two pictures a frame apart differ no more where a layer, or the lap,
/// begins again than elsewhere: the sum of the differences of their bytes
/// is at most a quarter over the greatest of the 24 pairs before.
///
/// Catches: a wrap at another number of pixels than the copies' distance.
#[test]
fn two_moments_at_a_wrap_look_alike() {
    let size = SurfaceSize::new(480, 270);
    let mut simd = SimdRenderer::new();
    let mut player = Player::new(&mut simd, size).unwrap();
    let mut wraps: Vec<u64> = (0..LAYERS)
        .map(|l| {
            let m = player.meadow();
            (1..).find(|&f| m.moved(l, f) < m.moved(l, f - 1)).unwrap()
        })
        .collect();
    // The hero's lap ends before its layer's, which starts at the left edge.
    let m = player.meadow();
    wraps.push((1..).find(|&f| m.place(f) < m.place(f - 1)).unwrap());
    for wrap in wraps {
        let mut last: Option<Vec<u8>> = None;
        let mut steps = Vec::new();
        for f in wrap - 25..=wrap {
            let mut target = Target::new(size);
            player
                .draw(&mut simd, f, TileSize::T16, &mut target)
                .unwrap();
            let now = target.into_bytes();
            if let Some(last) = &last {
                let by = |(a, b): (&u8, &u8)| u64::from(a.abs_diff(*b));
                steps.push(last.iter().zip(&now).map(by).sum::<u64>());
            }
            last = Some(now);
        }
        let at = steps.pop().unwrap();
        let most = steps.into_iter().max().unwrap();
        assert!(4 * at <= 5 * most, "at frame {wrap}: {at}, before {most}");
    }
}

/// The platforms are under the hero's feet: at each platform's middle it
/// stands at the platform's height, and it leaps from and lands within its
/// ends.
///
/// Catches: a leap or a platform moved without the other.
#[test]
fn the_platforms_are_landed_on() {
    for p in FLOATING {
        let (left, up, _) = p;
        let right = track::right_end(p);
        assert_eq!(track::height((left + right) / 2.0), [up, 0.0]);
        let l = track::LEAPS.iter().find(|l| l.x1 > left && l.x1 < right);
        assert_eq!(l.map(|l| l.h1), Some(up));
        let l = track::LEAPS.iter().find(|l| l.x0 > left && l.x0 < right);
        assert_eq!(l.map(|l| l.h0), Some(up));
    }
}

/// `cpu` and `simd` draw a frame alike, at a leap and across the lap's end;
/// a player that drew others before draws the same; after a frame it holds
/// the stills' rasters only, and closed it holds nothing.
///
/// Catches: a raster of the last frame drawn or left held; a still made
/// again.
#[test]
fn the_renderers_agree_and_rasters_are_released() {
    let size = SurfaceSize::new(480, 270);
    let (mut cpu, mut simd) = (CpuRenderer::new(), SimdRenderer::new());
    let mut a = Player::new(&mut cpu, size).unwrap();
    let mut b = Player::new(&mut simd, size).unwrap();
    let stills = a.meadow().stills().len();
    let lap = (LAP / RUN) as u64;
    for f in [0, 150, 230, lap - 1, lap] {
        let (mut x, mut y) = (Target::new(size), Target::new(size));
        a.draw(&mut cpu, f, TileSize::T16, &mut x).unwrap();
        b.draw(&mut simd, f, TileSize::T16, &mut y).unwrap();
        assert_eq!(x.as_bytes(), y.as_bytes(), "frame {f}");
        assert_eq!((a.held(), b.held()), (stills, stills));
    }
    let held: Vec<_> = b.rasters().collect();
    b.close(&mut simd).unwrap();
    for id in held {
        assert!(spinext_core::Renderer::release(&mut simd, id).is_err());
    }
}

/// The scene keeps being a game's: a frame has hundreds of instances,
/// scores of groups and at least a hundred rasters to make, whose bounds
/// lie on or near the surface, all over a lap.
///
/// Catches: the art's culling broken either way; a sprite that moves drawn
/// anew each frame.
#[test]
fn the_load_is_a_games() {
    let m = Meadow::new(HD);
    let lap = (LAP / RUN) as u64;
    for f in (0..lap).step_by(97) {
        let out = moment(&m, f);
        let n = (out.marks.len(), out.groups.len(), out.makes.len());
        assert!((700..1500).contains(&n.0), "frame {f}: {n:?}");
        assert!((60..200).contains(&n.1), "frame {f}: {n:?}");
        assert!((150..500).contains(&n.2), "frame {f}: {n:?}");
        for make in &out.makes {
            let [a, b] = columns(&m.paths()[make.shape.0], make.at);
            assert!(b > -400.0 && a < 2320.0, "frame {f}: {make:?}");
        }
    }
}
