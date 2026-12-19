// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/017 step g1-t, the layer (g6): `Layer::begin_frame`'s levels
//! ("Levels in the layer", rule Q5 (a)): the smallest power of two at
//! least the frame's largest norm when that norm exceeds the current
//! level or is at most a quarter of it, else the current level; the
//! level held as pending, made current by a successful commit, discarded
//! by a failed commit or an abandoned frame.
//!
//! Every test is ignored until step g6 implements `begin_frame`
//! (`#[ignore = "g6"]`).
//!
//! The design does not say what a new layer's current level is, so the
//! tests assert nothing about it beyond the rule's own output (a power
//! of two at least the norm) and test every transition from the level
//! the first committed frame sets. Not written here, because the design
//! leaves their shapes open (`request_flat`'s closure and `FlatRef`'s
//! variants other than `Pending(i)`, `Make`'s variant for a prepared
//! fill): the flat map, pending uploads, `Make::Placed`, the commit's
//! validation, a failing commit's unwinding of uploads and rasters, and
//! the retirement of the old level's paths.
//!
//! Each test's comment names the mutation it is meant to catch.

use spinext_core::flat_renderer::{FlatId, FlatRenderer};
use spinext_core::{
    Error, FillRule, FlatPath, Frame, Intermediates, Placed, PreparedFill, RasterBytes, RasterId,
    RasterValue, Renderer, Segment, Target, TileSize, TimelineValue,
};
use spinext_retain::Layer;

/// A renderer that issues ids and refuses a fill with no segment. The
/// flat methods take no path: these tests request none.
#[derive(Default)]
struct Fake {
    next: u32,
}

impl Renderer for Fake {
    fn name(&self) -> &str {
        "fake"
    }

    fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, Error> {
        if fill.segments.is_empty() {
            return Err(Error::TooManySegments { count: 0 });
        }
        self.next += 1;
        Ok(RasterId(self.next))
    }

    fn release(&mut self, _raster: RasterId) -> Result<(), Error> {
        Ok(())
    }

    fn raster_value(&mut self, _raster: RasterId) -> Result<RasterValue, Error> {
        panic!("the level tests read no raster")
    }

    fn render(
        &mut self,
        _frame: &Frame,
        _tile: TileSize,
        _target: &mut Target,
    ) -> Result<(), Error> {
        panic!("the level tests render nothing")
    }
}

impl Intermediates for Fake {
    fn completed(&self) -> TimelineValue {
        TimelineValue::default()
    }

    fn ready_at(&self, _raster: RasterId) -> Result<Option<TimelineValue>, Error> {
        Ok(Some(TimelineValue::default()))
    }

    fn wait_until(&self, _value: TimelineValue) {}

    fn bytes(&self, _raster: RasterId) -> Result<RasterBytes, Error> {
        panic!("the level tests read no size")
    }
}

impl FlatRenderer for Fake {
    fn upload_flat(&mut self, _flat: &FlatPath) -> Result<FlatId, Error> {
        panic!("the level tests upload no path")
    }

    fn rasterize_placed(&mut self, _flat: FlatId, _placed: &Placed) -> Result<RasterId, Error> {
        panic!("the level tests place no path")
    }

    fn rasterize_placed_all(&mut self, fills: &[(FlatId, Placed)]) -> Result<Vec<RasterId>, Error> {
        assert!(fills.is_empty(), "the level tests place no path");
        Ok(Vec::new())
    }

    fn release_flat(&mut self, _flat: FlatId) -> Result<(), Error> {
        panic!("the level tests release no path")
    }

    fn flat_bytes(&self, _flat: FlatId) -> Result<u64, Error> {
        panic!("the level tests read no path size")
    }
}

/// A fill the fake accepts.
fn good() -> PreparedFill {
    PreparedFill {
        segments: vec![Segment::new(0, 0, 32, 32)],
        rule: FillRule::NonZero,
    }
}

/// A fill the fake refuses, so that the commit fails.
fn refused() -> PreparedFill {
    PreparedFill {
        segments: Vec::new(),
        rule: FillRule::NonZero,
    }
}

/// Whether `v` is a power of two (positive, finite, mantissa zero).
fn power_of_two(v: f64) -> bool {
    v.is_finite() && v > 0.0 && (v.to_bits() & ((1u64 << 52) - 1)) == 0
}

/// A layer whose current level is set by one committed frame of norm 3,
/// and that level.
fn layer_at_first_level(r: &mut Fake) -> (Layer<u8>, f64) {
    let mut layer: Layer<u8> = Layer::new();
    let l = layer.begin_frame(3.0);
    layer
        .request(1, |_| Ok::<_, ()>((good(), ())))
        .expect("the closure succeeds");
    layer.commit(r).expect("the fake accepts the fill");
    (layer, l)
}

/// The first frame's level is a power of two at least its norm, for
/// norms on, between and below powers of two.
///
/// Mutations caught: the level rounded down (3 gives 2); the norm
/// returned unrounded; the comparison with the current level skipped so
/// that a fresh layer returns its initial value whatever the norm.
#[test]
#[ignore = "g6"]
fn first_level_is_a_power_of_two_at_least_the_norm() {
    for norm in [3.0, 4.0, 0.3, 1.0, 1000.5, 2f64.powi(-10) * 1.5] {
        let mut layer: Layer<u8> = Layer::new();
        let l = layer.begin_frame(norm);
        assert!(power_of_two(l) && l >= norm, "norm {norm}: level {l}");
    }
}

/// From a current level ℓ: a norm in (ℓ/4, ℓ] keeps ℓ; at most ℓ/4 gives
/// the smallest power of two at least it; past ℓ gives the smallest
/// power of two at least it. Each probe is abandoned, so ℓ stays current.
///
/// Mutations caught: no hysteresis (ℓ/2 gives ℓ/2); the coarser test
/// with < for ≤ ℓ/4 (ℓ/4 keeps ℓ); the finer test with ≥ for > ℓ (ℓ
/// gives 2ℓ); an abandoned frame making its level current (later probes
/// see another ℓ); powers of four (3ℓ gives 4ℓ but 1.5ℓ gives 4ℓ too).
#[test]
#[ignore = "g6"]
fn hysteresis_from_the_current_level() {
    let mut r = Fake::default();
    let (mut layer, l) = layer_at_first_level(&mut r);
    assert!(power_of_two(l) && l >= 3.0, "first level {l}");
    for (norm, want) in [
        (l, l),
        (l * 0.5, l),
        (l * 0.3, l),
        (f64::from_bits((l / 4.0).to_bits() + 1), l),
        (l / 4.0, l / 4.0),
        (l / 5.0, l / 4.0),
        (l / 8.0, l / 8.0),
        (l / 8.0 * 1.0001, l / 4.0),
        (f64::from_bits(l.to_bits() + 1), 2.0 * l),
        (l * 1.5, 2.0 * l),
        (l * 2.0, 2.0 * l),
        (l * 3.0, 4.0 * l),
    ] {
        let got = layer.begin_frame(norm);
        assert_eq!(
            got.to_bits(),
            want.to_bits(),
            "ℓ = {l}, norm {norm}: {got}, want {want}"
        );
        layer.abandon();
    }
}

/// A successful commit makes the frame's level current: after a frame at
/// 4ℓ commits, a norm of 2ℓ keeps 4ℓ (it is above a quarter of it), where
/// from ℓ it would give 2ℓ; after a frame at ℓ/2 commits (ℓ/2 is at most
/// a quarter of 4ℓ), a norm of ℓ/3 keeps ℓ/2, where from 4ℓ it would give
/// ℓ/2 too but from ℓ it would keep ℓ.
///
/// Mutations caught: commit not making the pending level current;
/// `begin_frame` making its level current at once (then the abandoned
/// probes of [`hysteresis_from_the_current_level`] fail instead).
#[test]
#[ignore = "g6"]
fn commit_makes_the_level_current() {
    let mut r = Fake::default();
    let (mut layer, l) = layer_at_first_level(&mut r);
    assert_eq!(layer.begin_frame(3.0 * l).to_bits(), (4.0 * l).to_bits());
    layer.commit(&mut r).expect("an empty frame commits");
    assert_eq!(layer.begin_frame(2.0 * l).to_bits(), (4.0 * l).to_bits());
    layer.abandon();
    // Back down: a norm at most a quarter of 4ℓ.
    assert_eq!(layer.begin_frame(l / 2.0).to_bits(), (l / 2.0).to_bits());
    layer.commit(&mut r).expect("an empty frame commits");
    assert_eq!(layer.begin_frame(l / 3.0).to_bits(), (l / 2.0).to_bits());
    layer.abandon();
}

/// A failed commit discards the frame's level: after a frame at 4ℓ whose
/// commit fails, a norm of 2ℓ gives 2ℓ (from ℓ), not 4ℓ.
///
/// Mutations caught: the pending level made current before the
/// renderer's calls, or kept on failure.
#[test]
#[ignore = "g6"]
fn failed_commit_discards_the_level() {
    let mut r = Fake::default();
    let (mut layer, l) = layer_at_first_level(&mut r);
    assert_eq!(layer.begin_frame(3.0 * l).to_bits(), (4.0 * l).to_bits());
    layer
        .request(2, |_| Ok::<_, ()>((refused(), ())))
        .expect("the closure succeeds");
    assert!(layer.commit(&mut r).is_err(), "the fake refuses the fill");
    assert_eq!(
        layer.begin_frame(2.0 * l).to_bits(),
        (2.0 * l).to_bits(),
        "the failed frame's level stayed"
    );
    layer.abandon();
}

/// A zoom oscillating across a power of two changes the level once: from
/// ℓ, norms 0.9ℓ, 1.1ℓ, 0.9ℓ, 1.1ℓ, ... (each frame committed) give ℓ,
/// 2ℓ, then 2ℓ every frame.
///
/// Mutations caught: no hysteresis (the level alternates every frame).
#[test]
#[ignore = "g6"]
fn oscillation_changes_the_level_once() {
    let mut r = Fake::default();
    let (mut layer, l) = layer_at_first_level(&mut r);
    let mut levels = Vec::new();
    for k in 0..8 {
        let norm = if k % 2 == 0 { 0.9 * l } else { 1.1 * l };
        levels.push(layer.begin_frame(norm));
        layer.commit(&mut r).expect("an empty frame commits");
    }
    let mut want = vec![l];
    want.extend([2.0 * l; 7]);
    assert_eq!(levels, want, "ℓ = {l}");
}
