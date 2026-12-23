// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Check 15 (images) and the generators of frames with images.
//!
//! The check is run against a renderer that accepts every call and draws
//! nothing. The generators are held to what the check's documentation says
//! of their frames.

use std::collections::{BTreeMap, BTreeSet};

use spinext_core::{
    Error, Frame, ImageDesc, ImageId, ImageKind, PreparedFill, RasterId, RasterValue, Rect,
    Renderer, SurfaceSize, Target, TexelRect, TileSize, validate_frame, validate_frame_with_images,
};
use spinext_testkit::conformance::{self, Check, RendersIntoImages, Report};
use spinext_testkit::generate::{ImageStepKind, image_scene, image_sequence};
use spinext_testkit::image_scene::{ImageSceneDesc, footprint};

const SIZE: SurfaceSize = SurfaceSize::new(37, 29);

/// Gives out ids, accepts every call and draws nothing.
#[derive(Default)]
struct AcceptsAll {
    rasters: u32,
    images: u32,
}

impl Renderer for AcceptsAll {
    fn name(&self) -> &str {
        "accepts-all"
    }

    fn rasterize(&mut self, _fill: &PreparedFill) -> Result<RasterId, Error> {
        self.rasters += 1;
        Ok(RasterId(self.rasters))
    }

    fn release(&mut self, _raster: RasterId) -> Result<(), Error> {
        Ok(())
    }

    fn raster_value(&mut self, _raster: RasterId) -> Result<RasterValue, Error> {
        Ok(RasterValue::default())
    }

    fn render(&mut self, _: &Frame, _: TileSize, _: &mut Target) -> Result<(), Error> {
        Ok(())
    }

    fn create_image(&mut self, _desc: ImageDesc) -> Result<ImageId, Error> {
        self.images += 1;
        Ok(ImageId(self.images))
    }

    fn write_image(&mut self, _: ImageId, _: TexelRect, _: &[u8]) -> Result<(), Error> {
        Ok(())
    }

    fn release_image(&mut self, _image: ImageId) -> Result<(), Error> {
        Ok(())
    }
}

impl RendersIntoImages for AcceptsAll {
    fn render_into_image(
        &mut self,
        _: &Frame,
        _: TileSize,
        _: &[Rect],
        _: ImageId,
    ) -> Result<(), Error> {
        Ok(())
    }
}

/// The rules under which `report` has failures.
fn rules(report: &Report) -> BTreeSet<&'static str> {
    report.failures.iter().map(|f| f.rule).collect()
}

#[test]
fn check_15_is_outside_the_list() {
    assert_eq!(Check::Images.number(), 15);
    assert_eq!(Check::Images.title(), "images");
    assert!(!Check::ALL.contains(&Check::Images));
}

/// A renderer that accepts everything and draws nothing fails under every
/// rule the check covers.
#[test]
fn a_renderer_that_accepts_everything_fails() {
    let mut r = AcceptsAll::default();
    let report = conformance::check_images(spinext_core::prepare, &mut r);
    let found = rules(&report);
    for rule in ["R50", "R44", "R46", "P7"] {
        assert!(found.contains(rule), "{rule} not in {found:?}");
    }
    let report = conformance::check_renders_into_images(spinext_core::prepare, &mut r);
    assert!(rules(&report).contains("R46"), "{report}");
}

/// The scene's frame with raster and image ids that are its fills' and
/// images' numbers.
fn frame(scene: &ImageSceneDesc) -> Frame {
    let rasters: BTreeMap<_, _> = scene
        .scene
        .fills
        .keys()
        .map(|&f| (f, RasterId(f.0)))
        .collect();
    let images: Vec<ImageId> = (0..scene.images.len() as u32).map(ImageId).collect();
    scene.to_frame(&rasters, &images).expect("every fill")
}

fn scenes() -> impl Iterator<Item = ImageSceneDesc> {
    (0..120).map(|seed| image_scene(seed, SIZE))
}

/// The generated scenes hold what check 15 says they hold.
#[test]
fn generated_scenes_cover_the_cases() {
    let on = Rect::of_surface(SIZE);
    let mut shown = BTreeSet::new();
    let mut past = [false; 4];
    let (mut parts, mut breaks, mut clipped, mut nested, mut shared) = (0, 0, 0, 0, 0);
    for scene in scenes() {
        let f = &scene.scene.frame;
        assert!(!scene.paints.is_empty());
        assert!(scene.paints.is_sorted_by(|a, b| a.instance < b.instance));
        clipped += usize::from(f.groups.iter().any(|g| g.clip.is_some()));
        let mut used = BTreeSet::new();
        for p in &scene.paints {
            let image = &scene.images[p.image.0 as usize];
            let at = footprint(p);
            shared += usize::from(!used.insert(p.image));
            parts += usize::from(p.source != TexelRect::of_image(image.desc));
            let group = f.instances[p.instance as usize].group;
            nested += usize::from(group != 0);
            if at.x0 < on.x1 && at.x1 > 0 && at.y0 < on.y1 && at.y1 > 0 {
                shown.insert((p.m, image.desc.kind == ImageKind::Color, image.desc.opaque));
                past[0] |= at.x0 < 0;
                past[1] |= at.y0 < 0;
                past[2] |= at.x1 > on.x1;
                past[3] |= at.y1 > on.y1;
            }
            if image.desc.kind == ImageKind::Color {
                let bad = |t: &[u8; 4]| t[..3].iter().any(|&c| c > t[3]);
                breaks += usize::from(image.texels.as_chunks::<4>().0.iter().any(bad));
            }
        }
    }
    for m in 0..=8 {
        for kind in [(true, false), (true, true), (false, false)] {
            assert!(shown.contains(&(m, kind.0, kind.1)), "m {m} {kind:?}");
        }
    }
    assert_eq!(past, [true; 4], "footprints past each edge");
    for (what, n) in [
        ("sources that are part of an image", parts),
        ("texels that break R5", breaks),
        ("group clips", clipped),
        ("paints in groups", nested),
        ("paints that share an image", shared),
    ] {
        assert!(n >= 20, "{what}: {n}");
    }
}

/// The frames without their paints are valid.
#[test]
fn generated_frames_without_paints_are_valid() {
    for scene in scenes() {
        let mut f = frame(&scene);
        f.paints.clear();
        validate_frame(&f, |_| true).expect("valid");
    }
}

/// The frames are valid, also after each step of a sequence.
#[test]
#[ignore = "i2"]
fn generated_frames_are_valid() {
    let check = |scene: &ImageSceneDesc| {
        let of = |id: ImageId| scene.images.get(id.0 as usize).map(|i| i.desc);
        for image in &scene.images {
            image.desc.validate().expect("a valid image");
        }
        validate_frame_with_images(&frame(scene), |_| true, of).expect("a valid frame");
    };
    scenes().for_each(|s| check(&s));
    for seed in 0..12 {
        let sequence = image_sequence(seed, SIZE, 24);
        for step in &sequence.steps {
            check(&step.scene);
            for &(i, rect) in &step.written {
                let image = &step.scene.images[i];
                let n = image.rows(rect).len();
                image.desc.validate_write(rect, n).expect("a valid write");
            }
        }
    }
}

/// Every kind of step occurs, changes what it says, and is damaged only
/// in part in most steps.
#[test]
fn generated_sequences_cover_the_steps() {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    let mut partial = 0;
    for seed in 0..12 {
        let sequence = image_sequence(seed, SIZE, 24);
        assert_eq!(sequence.steps.len(), 24);
        let mut before = &sequence.initial;
        for step in &sequence.steps {
            let scene = &step.scene;
            let (old, new) = (&before.paints, &scene.paints);
            let same_but_m = old.len() == new.len()
                && old.iter().zip(new).filter(|(a, b)| a.m != b.m).count() == 1;
            match step.kind {
                ImageStepKind::Enlarge => assert!(same_but_m),
                ImageStepKind::WriteTexels => assert_eq!(step.written.len(), 1),
                ImageStepKind::Remake | ImageStepKind::MakeAgain => {
                    assert_eq!(step.made.len(), 1);
                }
                _ => assert!(step.made.is_empty() && step.written.is_empty()),
            }
            let whole = Rect::of_surface(SIZE);
            let covers = |d: &Rect| d.x0 <= 0 && d.y0 <= 0 && d.x1 >= whole.x1 && d.y1 >= whole.y1;
            partial += usize::from(!scene.scene.frame.damage.iter().any(covers));
            *seen.entry(format!("{:?}", step.kind)).or_default() += 1;
            before = scene;
        }
    }
    assert_eq!(seen.len(), ImageStepKind::ALL.len(), "{seen:?}");
    assert!(partial >= 100, "{partial} steps with partial damage");
}
