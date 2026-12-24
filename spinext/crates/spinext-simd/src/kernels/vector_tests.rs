// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The vector forms of the row kernels against the scalar forms: equal
//! bytes for every length from 0 to 67, at starts throughout a buffer so
//! that unaligned starts and every split between vector body and scalar
//! tail occur, for every pair of byte inputs of `group_factor_row`
//! (c, o), `blend_row` (cov, o) and `close_row_uniform` (byte, f) for
//! 0 < f < 255, and for seeded random inputs rich in 0, 1, 254 and 255
//! (`close_row`'s (t, f) pairs only so).

use spinext_core::FillRule;
use spinext_testkit::rng::Rng;

use super::{Kernels, scalar};

/// Every length a test covers: 0 to 67, more than four 16-pixel steps.
const LENGTHS: std::ops::RangeInclusive<usize> = 0..=67;

/// Starts into a buffer: aligned and not, at every residue modulo 4, and
/// some modulo 16.
const OFFSETS: [usize; 6] = [0, 1, 2, 3, 7, 13];

/// The byte values most likely to expose an edge case.
const SPECIAL: [u8; 4] = [0, 1, 254, 255];

/// A random byte, half the time one of [`SPECIAL`].
fn byte(rng: &mut Rng) -> u8 {
    if rng.below(2) == 0 {
        SPECIAL[rng.below(SPECIAL.len())]
    } else {
        rng.below(256) as u8
    }
}

fn pixel(rng: &mut Rng) -> [u8; 4] {
    std::array::from_fn(|_| byte(rng))
}

/// R48 on every (c, o) pair: 256 clip coverages in one row, for each o,
/// at every offset; then every length at every offset on random bytes.
///
/// Mutation checked: the NEON `group_factor_row` ignoring `o` (taking
/// 255) fails this test. The SSE2 form is checked by the same test on
/// x86-64 (CI).
#[test]
fn group_factor_row_vector_equals_scalar() {
    let all: Vec<u8> = (0..=255).collect();
    for o in 0..=255u8 {
        for off in OFFSETS {
            let mut clip = vec![0u8; off];
            clip.extend_from_slice(&all);
            let mut want = vec![0u8; clip.len()];
            let mut got = vec![0u8; clip.len()];
            scalar::group_factor_row(&clip[off..], o, &mut want[off..]);
            Kernels::Vector.group_factor_row(&clip[off..], o, &mut got[off..]);
            assert_eq!(got, want, "o {o}, offset {off}");
        }
    }
    let mut rng = Rng::new(0x51D_3301);
    for len in LENGTHS {
        for off in OFFSETS {
            let clip: Vec<u8> = (0..off + len).map(|_| byte(&mut rng)).collect();
            let o = byte(&mut rng);
            let mut want = vec![7u8; off + len + 5];
            let mut got = want.clone();
            scalar::group_factor_row(&clip[off..], o, &mut want[off..off + len]);
            Kernels::Vector.group_factor_row(&clip[off..], o, &mut got[off..off + len]);
            assert_eq!(got, want, "length {len}, offset {off}");
        }
    }
}

/// One random case of a colour kernel: `dst` and the inputs, `len`
/// pixels starting at `off`, with a margin after them that must stay
/// as it was.
struct Rows {
    dst: Vec<[u8; 4]>,
    t: Vec<[u8; 4]>,
    bytes: Vec<u8>,
}

impl Rows {
    fn random(rng: &mut Rng, off: usize, len: usize) -> Self {
        let n = off + len + 5;
        Self {
            dst: (0..n).map(|_| pixel(rng)).collect(),
            t: (0..n).map(|_| pixel(rng)).collect(),
            bytes: (0..n).map(|_| byte(rng)).collect(),
        }
    }
}

/// R38, R39: every length at every offset, 20 random cases each, with
/// random opacity and colour; then every (cov, o) pair with colours
/// that are and are not premultiplied.
///
/// Mutation checked: the NEON `blend_row` starting its scalar tail one
/// pixel late fails this test. The SSE2 form is checked by the same test
/// on x86-64 (CI).
#[test]
fn blend_row_vector_equals_scalar() {
    let mut rng = Rng::new(0x51D_3302);
    for len in LENGTHS {
        for off in OFFSETS {
            for _ in 0..20 {
                let rows = Rows::random(&mut rng, off, len);
                let (o, color) = (byte(&mut rng), pixel(&mut rng));
                let cov = &rows.bytes[off..off + len];
                let mut want = rows.dst.clone();
                let mut got = rows.dst.clone();
                scalar::blend_row(&mut want[off..off + len], cov, o, color);
                Kernels::Vector.blend_row(&mut got[off..off + len], cov, o, color);
                assert_eq!(got, want, "length {len}, offset {off}, o {o}, {color:?}");
            }
        }
    }
    let cov: Vec<u8> = (0..=255).collect();
    let dst: Vec<[u8; 4]> = (0..=255u8)
        .map(|v| [v, 255 - v, v.wrapping_mul(7), v ^ 0x5A])
        .collect();
    for color in [
        [255; 4],
        [128, 0, 0, 128],
        [13, 200, 77, 200],
        [255, 1, 0, 0],
    ] {
        for o in 0..=255u8 {
            let mut want = dst.clone();
            let mut got = dst.clone();
            scalar::blend_row(&mut want, &cov, o, color);
            Kernels::Vector.blend_row(&mut got, &cov, o, color);
            assert_eq!(got, want, "o {o}, {color:?}");
        }
    }
}

/// [`blend_row_vector_equals_scalar`] with a colour a pixel: every length
/// at every offset, 20 random cases each.
///
/// Mutation checked: the NEON `blend_colors_row` starting its scalar tail
/// one pixel late fails this test. The SSE2 form is checked by the same
/// test on x86-64 (CI).
#[test]
fn blend_colors_row_vector_equals_scalar() {
    let mut rng = Rng::new(0x51D_3306);
    for len in LENGTHS {
        for off in OFFSETS {
            for _ in 0..20 {
                let rows = Rows::random(&mut rng, off, len);
                let o = byte(&mut rng);
                let (p, cov) = (&rows.t[off..off + len], &rows.bytes[off..off + len]);
                let mut want = rows.dst.clone();
                let mut got = rows.dst.clone();
                scalar::blend_colors_row(&mut want[off..off + len], p, cov, o);
                Kernels::Vector.blend_colors_row(&mut got[off..off + len], p, cov, o);
                assert_eq!(got, want, "length {len}, offset {off}, o {o}");
            }
        }
    }
}

/// R40 step 4 with a factor per pixel: every length at every offset, 20
/// random cases each; factors 0 and 255 occur often.
///
/// Mutation checked: the NEON `close_row` without the f = 255 select
/// (compositing where the group is passed through) fails this test.
/// The SSE2 form is checked by the same test on x86-64 (CI).
#[test]
fn close_row_vector_equals_scalar() {
    let mut rng = Rng::new(0x51D_3303);
    for len in LENGTHS {
        for off in OFFSETS {
            for _ in 0..20 {
                let rows = Rows::random(&mut rng, off, len);
                let (t, f) = (&rows.t[off..off + len], &rows.bytes[off..off + len]);
                let mut want = rows.dst.clone();
                let mut got = rows.dst.clone();
                scalar::close_row(&mut want[off..off + len], t, f);
                Kernels::Vector.close_row(&mut got[off..off + len], t, f);
                assert_eq!(got, want, "length {len}, offset {off}");
            }
        }
    }
}

/// R40 step 4 with a uniform factor: every (byte, f) pair for 0 < f <
/// 255, with each channel of t and of dst taking every byte value; then
/// every length at every offset on random inputs.
///
/// Mutation checked: the NEON `close_row_uniform` starting its scalar
/// tail one pixel late fails this test. The SSE2 form is checked by the
/// same test on x86-64 (CI).
#[test]
fn close_row_uniform_vector_equals_scalar() {
    for f in 1..=254u8 {
        for rot in 0..4 {
            let lane = |v: u8, k: usize| match (k + rot) % 4 {
                0 => v,
                1 => 255 - v,
                2 => v.wrapping_mul(29),
                _ => v.rotate_left(3),
            };
            let t: Vec<[u8; 4]> = (0..=255u8)
                .map(|v| std::array::from_fn(|k| lane(v, k)))
                .collect();
            let dst: Vec<[u8; 4]> = (0..=255u8)
                .map(|v| std::array::from_fn(|k| lane(v.wrapping_add(101), k + 1)))
                .collect();
            let mut want = dst.clone();
            let mut got = dst.clone();
            scalar::close_row_uniform(&mut want, &t, f);
            Kernels::Vector.close_row_uniform(&mut got, &t, f);
            assert_eq!(got, want, "f {f}, rotation {rot}");
        }
    }
    let mut rng = Rng::new(0x51D_3304);
    for len in LENGTHS {
        for off in OFFSETS {
            for _ in 0..20 {
                let rows = Rows::random(&mut rng, off, len);
                let f = rng.range(1, 254) as u8;
                let t = &rows.t[off..off + len];
                let mut want = rows.dst.clone();
                let mut got = rows.dst.clone();
                scalar::close_row_uniform(&mut want[off..off + len], t, f);
                Kernels::Vector.close_row_uniform(&mut got[off..off + len], t, f);
                assert_eq!(got, want, "length {len}, offset {off}, f {f}");
            }
        }
    }
}

/// Largest per-pixel cover magnitude within R7 (R8).
const COVER_MAX: i64 = 1 << 25;

/// Largest per-pixel area magnitude within R7 (R8).
const AREA_MAX: i64 = 2047 << 20;

/// A raster row for [`coverage_row_vector_equals_scalar`]: random covers
/// of every scale, and areas chosen so that V lands near a multiple of
/// 1024 up to ±6144 (the odd ones are where R33's rounding turns, and
/// ±1024 where R32's does; the even ones where the fill rules clamp or
/// fold), near a multiple of 4096 far out, or at random.
fn coverage_case(rng: &mut Rng, carry: i64, len: usize) -> (Vec<i32>, Vec<i32>) {
    let mut left = carry;
    let mut cover = Vec::with_capacity(len);
    let mut area = Vec::with_capacity(len);
    for _ in 0..len {
        let c = match rng.below(4) {
            0 => 0,
            1 => rng.range(-32, 32),
            2 => rng.range(-2048, 2048),
            _ => rng.range(-COVER_MAX, COVER_MAX),
        };
        left += c;
        let target = match rng.below(5) {
            0 => rng.range(-3, 3),
            1 => 1024 * rng.range(-6, 6) + rng.range(-3, 3),
            2 => 4096 * rng.range(-(1 << 19), 1 << 19) + rng.range(-3, 3),
            3 => rng.range(-(1 << 32) + 1, (1 << 32) - 1),
            _ => 64 * left - rng.range(-AREA_MAX, AREA_MAX),
        };
        // area = 64·left − V when that fits the area range.
        let a = 64 * left - target;
        let a = if (-AREA_MAX..=AREA_MAX).contains(&a) {
            a
        } else {
            rng.range(-AREA_MAX, AREA_MAX)
        };
        cover.push(c as i32);
        area.push(a as i32);
    }
    (cover, area)
}

/// R31 to R33 under both fill rules: every length at every offset, with
/// carries of both signs from 0 to the largest within R7, covers up to
/// 2^25 and areas up to 2047·2^20 in magnitude, and values near the
/// points where the fill rules turn.
///
/// Mutation checked: the EvenOdd fold in `coverage_row_blocked()` taking
/// `& 4096` in place of `& 4095` fails this test.
///
/// Mutation checked: either rule's rounding term in
/// `coverage_row_blocked()` as 1023 in place of 1024 fails this test.
#[test]
fn coverage_row_vector_equals_scalar() {
    let mut rng = Rng::new(0x51D_3305);
    let carries = |rng: &mut Rng| match rng.below(5) {
        0 => 0,
        1 => rng.range(-40, 40),
        2 => 32 * rng.range(-3, 3),
        3 => rng.range(-(1 << 26), 1 << 26),
        _ => [-(1i64 << 26), (1 << 26)][rng.below(2)],
    };
    for rule in [FillRule::NonZero, FillRule::EvenOdd] {
        for len in LENGTHS {
            for off in OFFSETS {
                for _ in 0..20 {
                    let carry = carries(&mut rng);
                    let (cover, area) = coverage_case(&mut rng, carry, off + len);
                    // The carry into the slice, so that its V values are the
                    // ones `coverage_case` targeted.
                    let carry = carry + cover[..off].iter().map(|&c| i64::from(c)).sum::<i64>();
                    let (cover, area) = (&cover[off..], &area[off..]);
                    let mut want = vec![9u8; off + len + 5];
                    let mut got = want.clone();
                    let end_want =
                        scalar::coverage_row(cover, area, carry, rule, &mut want[off..off + len]);
                    let end_got = Kernels::Vector.coverage_row(
                        cover,
                        area,
                        carry,
                        rule,
                        &mut got[off..off + len],
                    );
                    assert_eq!(
                        got, want,
                        "{rule:?}, length {len}, offset {off}, carry {carry}"
                    );
                    assert_eq!(end_got, end_want, "{rule:?}, length {len}, carry {carry}");
                }
            }
        }
    }
}

/// The multi-app glyph scene with a faded window, with rounded window
/// clips and without, so that every row kernel runs: per-pixel factors
/// where a clipped window meets a region, a uniform factor where the
/// faded window, unclipped, does. The vector and scalar kernels give the
/// same frame, at 1 and 8 threads and every tile size.
///
/// Mutation checked: the NEON `blend_row` starting its scalar tail one
/// pixel late fails this test. The SSE2 form is checked by the same test
/// on x86-64 (CI).
#[test]
fn renderer_gives_the_same_frame_with_vector_and_scalar_kernels() {
    use std::collections::BTreeMap;

    use spinext_core::{Color, Renderer, Target, TileSize};
    use spinext_testkit::goldens::pinned_multiapp_config;
    use spinext_testkit::multiapp::{
        Granularity, Interaction, MultiApp, Phase, WINDOW_RADIUS, WindowKind,
    };

    use crate::SimdRenderer;

    for radius in [None, Some(WINDOW_RADIUS)] {
        let mut app = MultiApp::new(pinned_multiapp_config(Granularity::Glyph))
            .expect("synthetic glyphs need no font");
        app.set_window_radius(radius);
        let doc = app.window_of(WindowKind::Document).expect("a document");
        app.record(&[Phase::new(
            Interaction::Fade {
                window: doc,
                to: 120,
            },
            1,
        )]);
        let (scene, _) = app.scene();
        for threads in [1, 8] {
            let mut frames = Vec::new();
            for kernels in [Kernels::Scalar, Kernels::Vector] {
                let mut r = SimdRenderer::with_threads_and_kernels(threads, kernels);
                assert_eq!(r.kernels(), kernels);
                let rasters: BTreeMap<_, _> = scene
                    .fills
                    .iter()
                    .map(|(&id, fill)| {
                        let prepared = spinext_core::prepare(fill).expect("the fill prepares");
                        (id, r.rasterize(&prepared).expect("the fill rasterizes"))
                    })
                    .collect();
                let frame = scene.to_frame(&rasters).expect("every fill rasterized");
                let targets: Vec<Target> = TileSize::ALL
                    .into_iter()
                    .map(|tile| {
                        let mut target = Target::filled(frame.size, Color::new(1, 2, 3, 4));
                        r.render(&frame, tile, &mut target)
                            .expect("the frame renders");
                        target
                    })
                    .collect();
                frames.push(targets);
            }
            for (k, (v, s)) in frames[1].iter().zip(&frames[0]).enumerate() {
                assert!(
                    v.as_bytes() == s.as_bytes(),
                    "window radius {radius:?}, {threads} threads, tile size {}: frames differ",
                    TileSize::ALL[k].pixels()
                );
            }
        }
    }
}
