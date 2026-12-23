// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The golden scenes with images: their names, their validity, and that
//! nothing else meets them. The comparison itself runs in the renderers'
//! crates.

use std::collections::BTreeSet;

use spinext_core::validate_frame_with_images;
use spinext_core::{
    Error, Frame, ImageDesc, ImageId, PreparedFill, RasterId, RasterValue, Renderer, Target,
    TexelRect, TileSize,
};
use spinext_testkit::fixtures;
use spinext_testkit::goldens::{self, RenderError};

/// Each scene's name is its own and starts with `image/`, no scene of
/// `goldens.txt` has one, and every fixture with images is a scene.
#[test]
fn image_scenes_have_names_of_their_own() {
    let scenes = goldens::image_scenes();
    let names: BTreeSet<&str> = scenes.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names.len(), scenes.len());
    assert!(names.iter().all(|n| n.starts_with("image/")));
    assert_eq!(names.len(), fixtures::frame_image_cases().len() + 2);
    assert!(names.contains("image/windows") && names.contains("image/page"));
    let plain = goldens::builtin_scenes();
    assert!(plain.iter().all(|s| !names.contains(s.name.as_str())));
}

/// Each scene's frame is one R7 accepts.
#[test]
fn image_scenes_are_valid() {
    for s in goldens::image_scenes() {
        let rasters = |r: RasterId| (r.0 as usize) < s.fills.len();
        let images = |i: ImageId| s.images.get(i.0 as usize).map(|c| c.desc);
        let got = validate_frame_with_images(&s.frame, rasters, images);
        assert_eq!(got, Ok(()), "{}", s.name);
    }
}

/// Takes any fill and frame, makes images up to `images` of them, and
/// counts what it holds.
struct Holds {
    images: u32,
    made: u32,
    held: i32,
}

impl Renderer for Holds {
    fn name(&self) -> &str {
        "holds"
    }
    fn rasterize(&mut self, _: &PreparedFill) -> Result<RasterId, Error> {
        self.held += 1;
        Ok(RasterId(0))
    }
    fn release(&mut self, _: RasterId) -> Result<(), Error> {
        self.held -= 1;
        Ok(())
    }
    fn raster_value(&mut self, _: RasterId) -> Result<RasterValue, Error> {
        unreachable!("no raster value is read")
    }
    fn render(&mut self, _: &Frame, _: TileSize, _: &mut Target) -> Result<(), Error> {
        Ok(())
    }
    fn create_image(&mut self, _: ImageDesc) -> Result<ImageId, Error> {
        if self.made == self.images {
            return Err(Error::NoImages);
        }
        self.held += 1;
        self.made += 1;
        Ok(ImageId(self.made - 1))
    }
    fn write_image(&mut self, _: ImageId, _: TexelRect, _: &[u8]) -> Result<(), Error> {
        Ok(())
    }
    fn release_image(&mut self, _: ImageId) -> Result<(), Error> {
        self.held -= 1;
        Ok(())
    }
}

/// A refused image is named by its index, and the scene's rasters and
/// images are released, there and after a whole render.
#[test]
fn a_refused_image_names_its_index_and_nothing_stays_held() {
    let scenes = goldens::image_scenes();
    let scene = scenes.last().expect("a scene");
    let n = scene.images.len();
    assert!(n >= 2);
    for images in 0..=n {
        let mut r = Holds {
            images: images as u32,
            made: 0,
            held: 0,
        };
        let got = goldens::render_image_scene(&mut r, scene);
        if images == n {
            assert!(got.is_ok(), "{got:?}");
        } else {
            assert_eq!(got, Err(RenderError::Image(images, Error::NoImages)));
        }
        assert_eq!(r.held, 0, "{images} images made");
    }
}
