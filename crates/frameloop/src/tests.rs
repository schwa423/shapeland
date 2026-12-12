// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Model tests: the loop drives a fake CPU-grid target whose "render" stamps
//! a per-frame value into the damaged rects, alongside an oracle grid that is
//! re-stamped every frame as if fully re-rendered. If blit-forward and the
//! history math are right, the produced image equals the oracle after every
//! frame, bit for bit (design/002, "Headless tests and goldens").

use super::*;
use damage::PixelRect;
use std::vec;
use std::vec::Vec;

const W: i32 = 64;
const H: i32 = 48;

fn bounds() -> PixelRect {
    PixelRect::new(0, 0, W, H)
}

struct Fake<const K: usize> {
    images: Vec<Vec<u8>>,
    /// The oracle: what the screen would hold if every frame were fully
    /// rendered from scratch.
    truth: Vec<u8>,
    /// Stamp value for the next render call; changes every frame.
    stamp: u8,
    identity_checks: u64,
}

impl<const K: usize> Fake<K> {
    fn new() -> Self {
        Self {
            images: vec![vec![0xAB; (W * H) as usize]; K], // garbage, nonzero
            truth: vec![0; (W * H) as usize],
            stamp: 0,
            identity_checks: 0,
        }
    }

    fn stamp_grid(grid: &mut [u8], damage: &Damage, value: u8) {
        for r in damage.iter_clamped(bounds()) {
            for y in r.y0..r.y1 {
                for x in r.x0..r.x1 {
                    grid[(y * W + x) as usize] = value;
                }
            }
        }
    }
}

impl<const K: usize> FrameOps for Fake<K> {
    fn blit_forward(&mut self, src: ImageId, dst: ImageId, damage: &Damage) {
        assert!(
            !damage.is_empty(),
            "contract: never called with empty damage"
        );
        assert_ne!(src, dst);
        for r in damage.iter_clamped(bounds()) {
            for y in r.y0..r.y1 {
                for x in r.x0..r.x1 {
                    let i = (y * W + x) as usize;
                    let v = self.images[src.0][i];
                    self.images[dst.0][i] = v;
                }
            }
        }
    }

    fn check_blit_identity(&mut self, current: ImageId, one_ago: ImageId) {
        self.identity_checks += 1;
        assert_eq!(
            self.images[current.0], self.images[one_ago.0],
            "blit-identity invariant violated (current {current:?} vs one_ago {one_ago:?})"
        );
    }

    fn render(&mut self, dst: ImageId, damage: &Damage) {
        assert!(
            !damage.is_empty(),
            "contract: never called with empty damage"
        );
        let value = self.stamp;
        // Stamp the produced image and the oracle identically; outside the
        // damage the image must already match the oracle via blit-forward.
        Self::stamp_grid(&mut self.truth, damage, value);
        let img = &mut self.images[dst.0];
        Self::stamp_grid(img, damage, value);
    }
}

/// Runs one frame and asserts the produced image matches the oracle.
fn checked_frame<const K: usize>(
    fl: &mut FrameLoop<K>,
    fake: &mut Fake<K>,
    frame_damage: Damage,
) -> FrameReport {
    fake.stamp = fake.stamp.wrapping_add(1);
    let report = fl.frame(fake, frame_damage);
    assert_eq!(
        fake.images[report.current.0], fake.truth,
        "produced image diverged from the full-render oracle"
    );
    report
}

fn rect_damage(rects: &[PixelRect]) -> Damage {
    let mut d = Damage::EMPTY;
    for &r in rects {
        d.add(r);
    }
    d
}

#[test]
fn first_frame_escalates_to_full_render_no_blit() {
    let mut fl = FrameLoop::<2>::new();
    let mut fake = Fake::<2>::new();
    let report = checked_frame(
        &mut fl,
        &mut fake,
        rect_damage(&[PixelRect::new(1, 1, 5, 5)]),
    );
    assert!(report.blit.is_empty());
    assert!(report.rendered.is_full());
    assert_eq!(fake.identity_checks, 0);
}

#[test]
fn second_frame_blits_everything_into_the_fresh_image() {
    let mut fl = FrameLoop::<2>::new();
    let mut fake = Fake::<2>::new();
    checked_frame(&mut fl, &mut fake, Damage::EMPTY);
    // Frame 1's target has never been rendered: unknown age, full blit.
    let report = checked_frame(
        &mut fl,
        &mut fake,
        rect_damage(&[PixelRect::new(0, 0, 8, 8)]),
    );
    assert!(report.blit.is_full());
    assert!(!report.rendered.is_full());
    assert_eq!(fake.identity_checks, 1);
}

#[test]
fn ab_steady_state_blits_exactly_the_previous_frames_damage() {
    let mut fl = FrameLoop::<2>::new();
    let mut fake = Fake::<2>::new();
    checked_frame(&mut fl, &mut fake, Damage::EMPTY);
    checked_frame(&mut fl, &mut fake, Damage::EMPTY);
    let d2 = rect_damage(&[PixelRect::new(10, 10, 20, 20)]);
    checked_frame(&mut fl, &mut fake, d2);
    let d3 = rect_damage(&[PixelRect::new(30, 5, 40, 15), PixelRect::new(0, 40, 64, 48)]);
    let r3 = checked_frame(&mut fl, &mut fake, d3);
    assert_eq!(r3.blit, d2, "steady state: blit == previous frame's damage");
    let r4 = checked_frame(&mut fl, &mut fake, Damage::EMPTY);
    assert_eq!(r4.blit, d3);
    assert!(r4.rendered.is_empty());
}

#[test]
fn full_render_recovery_costs_one_full_blit() {
    // The design/001 worked example, driven through the real loop.
    let mut fl = FrameLoop::<2>::new();
    let mut fake = Fake::<2>::new();
    for _ in 0..4 {
        checked_frame(
            &mut fl,
            &mut fake,
            rect_damage(&[PixelRect::new(2, 2, 6, 6)]),
        );
    }
    checked_frame(&mut fl, &mut fake, Damage::Full); // frame N
    let d = rect_damage(&[PixelRect::new(50, 30, 60, 40)]);
    let r1 = checked_frame(&mut fl, &mut fake, d); // frame N+1
    assert!(r1.blit.is_full(), "one whole-image blit to recover");
    let r2 = checked_frame(&mut fl, &mut fake, Damage::EMPTY); // frame N+2
    assert_eq!(r2.blit, d, "incremental again immediately after");
}

#[test]
fn reset_makes_the_next_frame_full_again() {
    let mut fl = FrameLoop::<2>::new();
    let mut fake = Fake::<2>::new();
    for _ in 0..3 {
        checked_frame(
            &mut fl,
            &mut fake,
            rect_damage(&[PixelRect::new(0, 0, 4, 4)]),
        );
    }
    fl.reset();
    assert_eq!(fl.frames_produced(), 0);
    // Simulate the textures having been recreated with garbage contents.
    fake.images = vec![vec![0xCD; (W * H) as usize]; 2];
    let report = checked_frame(
        &mut fl,
        &mut fake,
        rect_damage(&[PixelRect::new(9, 9, 12, 12)]),
    );
    assert!(report.rendered.is_full());
    assert!(report.blit.is_empty());
}

/// Tiny deterministic PRNG (SplitMix64) so the model run is reproducible.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `[0, n)`.
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn random_damage(rng: &mut Rng) -> Damage {
    match rng.below(10) {
        0 => Damage::EMPTY,
        1 => Damage::Full,
        _ => {
            let mut d = Damage::EMPTY;
            for _ in 0..=rng.below(3) {
                // Positions deliberately range past the bounds so clamping
                // paths get exercised.
                let x0 = rng.below((W + 20) as u64) as i32 - 10;
                let y0 = rng.below((H + 20) as u64) as i32 - 10;
                let w = rng.below(30) as i32;
                let h = rng.below(30) as i32;
                d.add(PixelRect::new(x0, y0, x0 + w, y0 + h));
            }
            d
        }
    }
}

fn model_run<const K: usize>(seed: u64, frames: u32) {
    let mut fl = FrameLoop::<K>::new();
    let mut fake = Fake::<K>::new();
    let mut rng = Rng(seed);
    for _ in 0..frames {
        // checked_frame asserts image == oracle after every single frame.
        checked_frame(&mut fl, &mut fake, random_damage(&mut rng));
    }
    assert!(fake.identity_checks > u64::from(frames) / 2);
}

#[test]
fn random_model_double_buffer() {
    for seed in 0..8 {
        model_run::<2>(seed, 300);
    }
}

#[test]
fn random_model_triple_buffer() {
    // The 001 age model generalizes to K=3 for free (OQ-9); hold it to that.
    for seed in 0..8 {
        model_run::<3>(seed, 300);
    }
}
