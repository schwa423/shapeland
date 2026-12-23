// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An opaque paint belongs to the use of an image (R50, D-130), on `cpu`,
//! `simd` and the staged model: the cases are `opaque_paint`'s, which
//! `gpu_opaque_paint.rs` runs on `metal`.
//!
//! `cpu` leaves nothing out and counts nothing; what `simd` leaves out no
//! output shows, so that count is tested inside its crate
//! (`compose/image_tests.rs`). The staged model draws every key and counts
//! those beneath an opaque one; its stages with the skip, which `metal`
//! runs, are run here on their own.

mod image_cases;
mod opaque_paint;
mod stage_check;

use image_cases::{StagedImages, cover_fill};
use opaque_paint::{Counted, Layer, SIZE, colors, frame_of};
use spinext_core::{Color, ImageId, RasterId, SurfaceSize, TileSize};
use spinext_cpu::CpuRenderer;
use spinext_metal::model::{ModelRenderer, packed, solid};
use spinext_simd::SimdRenderer;
use spinext_testkit::goldens::ImageGoldenScene;
use spinext_testkit::rng::Rng;
use stage_check::fill_bounds;

impl Counted for CpuRenderer {
    fn skipped(&mut self, _: SurfaceSize, _: TileSize) -> Option<u64> {
        None
    }
}

impl Counted for SimdRenderer {
    fn skipped(&mut self, _: SurfaceSize, _: TileSize) -> Option<u64> {
        None
    }
}

impl Counted for ModelRenderer {
    fn skipped(&mut self, size: SurfaceSize, tile: TileSize) -> Option<u64> {
        Some(self.keys_beneath_opaque(tile, size))
    }
}

/// Runs a case on a new renderer of each kind, `simd` with one thread and
/// with four.
fn each(case: fn(&mut dyn Counted)) {
    case(&mut CpuRenderer::new());
    case(&mut SimdRenderer::with_threads(1));
    case(&mut SimdRenderer::with_threads(4));
    case(&mut ModelRenderer::new());
}

/// Mutations checked: the flag of an image's first paint in a frame taken
/// for all its paints, and alpha read as stored in an opaque paint (each
/// renderer); the last paint's flag taken for all (model).
#[test]
fn both_ways_in_one_frame() {
    each(opaque_paint::both_ways_in_one_frame);
}

/// Mutations checked: alpha 255 in the colour word of a coverage image's
/// paint (model); an opaque paint of a coverage image read as 255 (`cpu`),
/// or taken to hide what is below it (`simd`).
#[test]
fn no_effect_on_coverage() {
    each(opaque_paint::no_effect_on_coverage);
}

/// Mutations checked: the colour word that the skip reads taken from the
/// first paint of an image, never opaque, or opaque for every colour image
/// (model).
#[test]
fn the_skip_follows_the_paint() {
    each(opaque_paint::the_skip_follows_the_paint);
}

/// Mutation checked: alpha read as stored in an opaque paint (each
/// renderer).
#[test]
fn alike_when_every_alpha_is_255() {
    each(opaque_paint::alike_when_every_alpha_is_255);
}

/// Mutation checked: an image's flag kept from the first frame that paints
/// it (each renderer).
#[test]
fn the_flag_changed_between_frames() {
    each(opaque_paint::the_flag_changed_between_frames);
}

/// The model renders into an image at once; `metal` does not wait.
///
/// Mutation checked: the opaque bit left out of the paint row.
#[test]
fn renders_into_images_keep_their_flags() {
    opaque_paint::frames_in_flight_keep_their_flags(&mut ModelRenderer::new());
}

/// Place's mark and segment's skip (design/007) on frames that paint one
/// image: the keys marked and the keys left out, in tiles, by the flags of
/// the paints.
///
/// Mutations checked: as [`the_skip_follows_the_paint`]'s.
#[test]
fn the_stages_skip_below_the_opaque_paint_only() {
    let image = colors(
        &mut Rng::new(0x0130_0007),
        (SIZE.width, SIZE.height),
        1..201,
    );
    let below = Layer::plain(Color::new(90, 0, 0, 100));
    // [below, image, below, image]: the flags of the two paints, the keys
    // marked and the keys left out of each tile.
    let cases = [
        ([false, false], 0, 0),
        ([true, false], 1, 1),
        ([false, true], 1, 3),
        ([true, true], 2, 3),
    ];
    for (flags, marked, left_out) in cases {
        let [p, q] = flags.map(|opaque| Layer::at_origin(&image, opaque));
        let layers = [below, p, below, q];
        let scene = ImageGoldenScene {
            name: format!("opaque {flags:?}"),
            fills: vec![cover_fill()],
            images: vec![image.clone()],
            frame: frame_of(Color::WHITE, RasterId(0), &[ImageId(0)], &layers),
        };
        for tile in TileSize::ALL {
            let s = StagedImages::run(&scene, tile).staged;
            let (view, size) = (s.pool.view(), s.size);
            let bounds = fill_bounds(&scene.fills);
            let items = packed::place_items_from_bounds(&s.tables, &bounds, &s.damage, tile, size);
            let key = packed::frame_key(&s.tables, &items, &s.damage);
            let placed = solid::place_solid(&items, &s.tables, &view, &s.damage, tile, size, key);
            let sorted = packed::sort_packed(&placed.keys, key);
            let all = packed::segment_packed(&sorted, &s.damage, key);
            let moved = solid::segment_solid(&sorted, &placed.records, &s.damage, key, tile);
            let t = tile.pixels();
            let tiles = u64::from(size.width.div_ceil(t) * size.height.div_ceil(t));
            assert_eq!(sorted.len() as u64, 4 * tiles, "{}: keys", s.what);
            assert_eq!(
                (
                    solid::solid_keys(&placed.records, tile),
                    solid::keys_skipped(&all, &moved)
                ),
                (marked * tiles, left_out * tiles),
                "{}: keys marked and left out",
                s.what
            );
        }
    }
}
