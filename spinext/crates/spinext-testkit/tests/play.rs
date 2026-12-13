// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `play` against a fake renderer that only records calls.

use std::collections::BTreeSet;
use std::sync::Arc;

use spinext_core::{
    Error, Fill, Frame, PreparedFill, RasterId, RasterValue, Rect, Renderer, SurfaceSize, Target,
    TileSize, validate_render,
};
use spinext_testkit::generate::{self, Sequence};
use spinext_testkit::play::{DamageMode, PlayError, Reuse, play};

const SIZE: SurfaceSize = SurfaceSize::new(37, 29);

/// Records every call. Each render writes the frame number into pixel
/// (0, 0) so the returned targets can be told apart.
#[derive(Default)]
struct Recorder {
    next: u32,
    held: BTreeSet<RasterId>,
    made: Vec<RasterId>,
    released: Vec<RasterId>,
    /// The damage of each render, and the rasters it named.
    renders: Vec<(Vec<Rect>, BTreeSet<RasterId>)>,
    /// Fail the render of this frame.
    fail_render: Option<usize>,
}

impl Renderer for Recorder {
    fn name(&self) -> &str {
        "recorder"
    }

    fn rasterize(&mut self, _fill: &PreparedFill) -> Result<RasterId, Error> {
        let id = RasterId(self.next);
        self.next += 1;
        self.held.insert(id);
        self.made.push(id);
        Ok(id)
    }

    fn release(&mut self, raster: RasterId) -> Result<(), Error> {
        self.released.push(raster);
        if self.held.remove(&raster) {
            Ok(())
        } else {
            Err(Error::UnknownRaster {
                raster,
                instance: None,
            })
        }
    }

    fn raster_value(&mut self, _raster: RasterId) -> Result<RasterValue, Error> {
        Ok(RasterValue::new())
    }

    fn render(&mut self, frame: &Frame, _tile: TileSize, target: &mut Target) -> Result<(), Error> {
        validate_render(frame, target, |id| self.held.contains(&id))?;
        let n = self.renders.len();
        if self.fail_render == Some(n) {
            return Err(Error::TargetSizeMismatch {
                target: target.size(),
                frame: frame.size,
            });
        }
        self.renders.push((
            frame.damage.clone(),
            frame.instances.iter().map(|i| i.raster).collect(),
        ));
        target.set_pixel(0, 0, spinext_core::Color::new(n as u8, 0, 0, 255));
        Ok(())
    }
}

fn prepare_empty(fill: &Fill) -> Result<PreparedFill, Error> {
    Ok(PreparedFill {
        segments: Vec::new(),
        rule: fill.rule,
    })
}

fn prepare_fails(_fill: &Fill) -> Result<PreparedFill, Error> {
    Err(Error::TooManySegments { count: 0 })
}

/// A sequence in which fills persist across frames, and fills are added
/// and dropped.
fn sequence() -> Sequence {
    (0..)
        .map(|seed| generate::sequence(seed, SIZE, 30))
        .find(|seq| {
            let used: Vec<BTreeSet<_>> = seq.scenes().map(|s| s.frame.used_fills()).collect();
            let distinct: BTreeSet<_> = used.iter().flatten().collect();
            let total: usize = used.iter().map(BTreeSet::len).sum();
            distinct.len() > 3 && total > 2 * distinct.len()
        })
        .expect("some seed qualifies")
}

fn used_per_frame(seq: &Sequence) -> Vec<usize> {
    seq.scenes().map(|s| s.frame.used_fills().len()).collect()
}

#[test]
fn retain_rasterizes_each_fill_once() {
    let seq = sequence();
    let mut r = Recorder::default();
    let targets = play(
        &seq,
        prepare_empty,
        &mut r,
        Reuse::Retain,
        DamageMode::Full,
        TileSize::T8,
    )
    .unwrap();
    assert_eq!(targets.len(), seq.frame_count());
    for (n, t) in targets.iter().enumerate() {
        assert_eq!(t.pixel(0, 0).r, n as u8, "a copy after each frame");
    }
    let distinct: BTreeSet<_> = seq.scenes().flat_map(|s| s.frame.used_fills()).collect();
    assert_eq!(r.made.len(), distinct.len());
    let mut released = r.released.clone();
    released.sort();
    assert_eq!(released, r.made, "each raster released exactly once");
    assert!(r.held.is_empty());
    // Each frame names one raster per fill it uses.
    for ((_, rasters), n) in r.renders.iter().zip(used_per_frame(&seq)) {
        assert_eq!(rasters.len(), n);
    }
}

#[test]
fn rebuild_rasterizes_every_frame() {
    let seq = sequence();
    let mut r = Recorder::default();
    play(
        &seq,
        prepare_empty,
        &mut r,
        Reuse::Rebuild,
        DamageMode::Full,
        TileSize::T4,
    )
    .unwrap();
    let per_frame = used_per_frame(&seq);
    assert_eq!(r.made.len(), per_frame.iter().sum::<usize>());
    assert_eq!(r.released, r.made, "released in the order made");
    assert!(r.held.is_empty());
    // No raster is named by two frames.
    let mut seen = BTreeSet::new();
    for (_, rasters) in &r.renders {
        for id in rasters {
            assert!(seen.insert(*id), "{id:?} reused");
        }
    }
}

#[test]
fn damage_matches_the_mode() {
    let seq = sequence();
    let whole = vec![Rect::of_surface(SIZE)];
    for reuse in [Reuse::Retain, Reuse::Rebuild] {
        let mut r = Recorder::default();
        play(
            &seq,
            prepare_empty,
            &mut r,
            reuse,
            DamageMode::Minimal,
            TileSize::T16,
        )
        .unwrap();
        assert_eq!(r.renders.len(), seq.frame_count());
        assert_eq!(r.renders[0].0, whole);
        for (k, step) in seq.steps.iter().enumerate() {
            assert_eq!(
                r.renders[k + 1].0,
                step.scene.frame.damage,
                "{reuse:?} frame {}",
                k + 1
            );
        }
        assert!(seq.steps.iter().any(|s| s.scene.frame.damage != whole));

        let mut r = Recorder::default();
        play(
            &seq,
            prepare_empty,
            &mut r,
            reuse,
            DamageMode::Full,
            TileSize::T16,
        )
        .unwrap();
        assert!(r.renders.iter().all(|(d, _)| *d == whole));
    }
}

#[test]
fn errors_release_what_is_held() {
    let seq = sequence();
    for reuse in [Reuse::Retain, Reuse::Rebuild] {
        let mut r = Recorder {
            fail_render: Some(3),
            ..Recorder::default()
        };
        let e = play(
            &seq,
            prepare_empty,
            &mut r,
            reuse,
            DamageMode::Minimal,
            TileSize::T8,
        )
        .unwrap_err();
        assert!(matches!(e, PlayError::Render { frame: 3, .. }), "{e}");
        assert!(r.held.is_empty(), "{reuse:?}: still held {:?}", r.held);

        let mut r = Recorder::default();
        let e = play(
            &seq,
            prepare_fails,
            &mut r,
            reuse,
            DamageMode::Full,
            TileSize::T8,
        )
        .unwrap_err();
        assert!(matches!(e, PlayError::Prepare { frame: 0, .. }), "{e}");
        assert!(r.made.is_empty());
    }
}

#[test]
fn changed_fill_content_is_refused() {
    let mut seq = sequence();
    // Give a fill that frame 0 uses new content in frame 1, under the
    // same id.
    let first = seq.initial.frame.instances[0];
    let mut fill = (*seq.initial.fills[&first.fill]).clone();
    fill.path.move_to(1.0, 1.0);
    let next = &mut seq.steps[0].scene;
    next.fills.insert(first.fill, Arc::new(fill));
    next.frame
        .instances
        .push(spinext_testkit::scene::InstanceDesc { group: 0, ..first });

    let mut r = Recorder::default();
    let e = play(
        &seq,
        prepare_empty,
        &mut r,
        Reuse::Retain,
        DamageMode::Full,
        TileSize::T8,
    )
    .unwrap_err();
    assert_eq!(
        e,
        PlayError::FillChanged {
            frame: 1,
            fill: first.fill
        }
    );
    assert!(r.held.is_empty());
}

#[test]
fn retain_accepts_equal_fills_in_distinct_arcs() {
    let shared = sequence();
    // The same sequence with every fill of every frame in its own Arc,
    // as a caller that builds each scene itself would have it.
    let mut copied = shared.clone();
    for scene in
        std::iter::once(&mut copied.initial).chain(copied.steps.iter_mut().map(|s| &mut s.scene))
    {
        for f in scene.fills.values_mut() {
            *f = Arc::new((**f).clone());
        }
    }
    let made = |seq: &Sequence| {
        let mut r = Recorder::default();
        play(
            seq,
            prepare_empty,
            &mut r,
            Reuse::Retain,
            DamageMode::Full,
            TileSize::T8,
        )
        .unwrap();
        r.made.len()
    };
    assert_eq!(made(&copied), made(&shared));
}

#[test]
fn retain_keeps_a_fill_across_frames_that_do_not_use_it() {
    use spinext_testkit::generate::{Step, StepKind};
    use spinext_testkit::scene::{FillId, SceneDesc};
    // Frames 0 and 2 use one scene's fills; frame 1 uses another's,
    // renumbered so the two share no id.
    let a = generate::scene(11, SIZE);
    let mut b = generate::scene(12, SIZE);
    b = SceneDesc {
        fills: b
            .fills
            .into_iter()
            .map(|(id, f)| (FillId(id.0 + 100), f))
            .collect(),
        frame: b.frame,
    };
    for inst in &mut b.frame.instances {
        inst.fill = FillId(inst.fill.0 + 100);
    }
    let step = |scene: &SceneDesc| Step {
        kind: StepKind::ReplaceFill,
        scene: scene.clone(),
    };
    let seq = Sequence {
        initial: a.clone(),
        steps: vec![step(&b), step(&a)],
    };
    let mut r = Recorder::default();
    play(
        &seq,
        prepare_empty,
        &mut r,
        Reuse::Retain,
        DamageMode::Minimal,
        TileSize::T8,
    )
    .unwrap();
    assert_eq!(r.made.len(), a.fills.len() + b.fills.len());
    assert_eq!(r.renders[0].1, r.renders[2].1, "frame 2 reuses frame 0's");
    assert_eq!(r.released.len(), r.made.len());
    assert!(r.held.is_empty());
}

/// A sequence whose steps add, remove, move and replace group clips
/// holds each clip's raster as an instance's: made once per fill under
/// [`Reuse::Retain`] (a clip moved by whole pixels keeps its raster),
/// once per frame that uses it under [`Reuse::Rebuild`], held while a
/// frame names it (the recorder validates every frame) and released
/// once.
#[test]
fn clipped_sequences_hold_clip_rasters() {
    let clips = generate::Options { clips: true };
    let mut clip_only = 0;
    let mut kinds = BTreeSet::new();
    for seed in 0..12 {
        let seq = generate::sequence_with(seed, SIZE, 30, clips);
        kinds.extend(seq.steps.iter().map(|s| s.kind));
        for s in seq.scenes() {
            clip_only += s.frame.used_fills().len() - s.frame.instance_fills().len();
        }
        let distinct: BTreeSet<_> = seq.scenes().flat_map(|s| s.frame.used_fills()).collect();
        for (reuse, made) in [
            (Reuse::Retain, distinct.len()),
            (Reuse::Rebuild, used_per_frame(&seq).iter().sum()),
        ] {
            let mut r = Recorder::default();
            let targets = play(
                &seq,
                prepare_empty,
                &mut r,
                reuse,
                DamageMode::Minimal,
                TileSize::T8,
            )
            .unwrap_or_else(|e| panic!("seed {seed}, {reuse:?}: {e}"));
            assert_eq!(targets.len(), seq.frame_count());
            assert_eq!(r.made.len(), made, "seed {seed}, {reuse:?}");
            let mut released = r.released.clone();
            released.sort();
            assert_eq!(released, r.made, "seed {seed}, {reuse:?}");
            assert!(r.held.is_empty());
        }
    }
    assert!(clip_only > 0, "no frame has a fill that only a clip names");
    for kind in generate::StepKind::CLIPS {
        assert!(kinds.contains(&kind), "no {kind} step");
    }
}
