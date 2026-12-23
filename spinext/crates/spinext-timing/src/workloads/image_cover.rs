// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `image-cover` blocks (design/024 prediction 9): what a full-screen
//! image costs against a full-screen fill, over Paris.
//!
//! A unit ([`super::IMAGE_COVER_UNITS`]) has one block, with stage markers
//! ([`image_cover_block`]). Its frame is the `bench` move frame of the
//! unit's scene ([`super::bench_blocks`]) plus one last instance, the cover
//! ([`super::Params::cover`]): a raster that covers every tile, opacity 255,
//! with one opaque colour ([`Cover::Fill`]), or with an opaque paint of an
//! image of the surface's size at m = 0 ([`Cover::Image`]). The cover's
//! raster and its image are made once, before the pixel check. A frame with
//! an image is drawn with the image form of composite and the fill's with
//! the plain form, so [`Cover::FillImageForm`] is the fill drawn with the
//! image form: against `fill` it gives the form's cost, against `image` the
//! paint's.
//!
//! Rows: those of a `bench` block with markers; `composite` is the one
//! prediction 9 reads.
//!
//! **Before timing** the frames of views A, B, A must equal byte for byte
//! those of the unit's reference renderer (`simd` for Paris) with the same
//! cover, and in each the cover must be the only key left in every tile: an
//! error otherwise, so no cover is timed that hides less than another.

use objc2::Message;
use spinext_core::{
    Color, Fill, FillRule, Frame, ImageDesc, ImageId, ImageKind, Instance, Paint, Path, Rect,
    Renderer, SurfaceSize, Target, TexelRect, TileSize, Transform,
};
use spinext_metal::renderer::testing::{Hooks, ImageHooks, KeyLog};
use spinext_testkit::rng::Rng;

use super::bench::{BenchKind, Cover, image_cover_block, scripted_views};
use super::bench_blocks::{BenchUnit, Checked, draw_with, load_unit, metal_of, timed_frame_with};
use super::host::{FrameFn, Host, Pace};
use super::stages::composite_form;
use crate::demo::frame::Stage;
use crate::demo::view::{RendererKind, View};

/// The fill's colour.
const FILL: Color = Color::new(38, 92, 140, 255);

/// How far the cover's raster passes the surface on every side: a tile of
/// the largest size, so that no edge of it lies in a tile of the surface.
const MARGIN: u32 = 16;

/// The texels of the cover's image: smooth gradients under fine seeded
/// detail, alpha 255.
fn picture(size: SurfaceSize) -> Vec<u8> {
    let (w, h) = (size.width as usize, size.height as usize);
    let mut rng = Rng::new(0x0117_C0FE);
    let mut bytes = Vec::with_capacity(4 * w * h);
    for y in 0..h {
        for x in 0..w {
            let detail = rng.below(32);
            let channel = |at: usize, of: usize| (at * 223 / of + detail) as u8;
            bytes.extend([channel(x, w), channel(y, h), channel(x + y, w + h), 255]);
        }
    }
    bytes
}

/// A cover on one renderer: the instance that goes last in its frames, and
/// the image that paints it.
struct CoverOn {
    instance: Instance,
    image: Option<(ImageId, ImageDesc)>,
}

impl CoverOn {
    /// Makes `cover`'s raster over a surface of `size` on `r`, and its image.
    fn new(r: &mut dyn Renderer, cover: Cover, size: SurfaceSize) -> Result<CoverOn, String> {
        let m = f64::from(MARGIN);
        let (x1, y1) = (f64::from(size.width) + m, f64::from(size.height) + m);
        let mut path = Path::new();
        path.move_to(-m, -m)
            .line_to(x1, -m)
            .line_to(x1, y1)
            .line_to(-m, y1)
            .close();
        let fill = Fill {
            path,
            rule: FillRule::NonZero,
            transform: Transform::IDENTITY,
        };
        let raster = spinext_core::prepare(&fill)
            .and_then(|f| r.rasterize(&f))
            .map_err(|e| format!("the cover's raster: {e:?}"))?;
        let image = match cover {
            Cover::Fill | Cover::FillImageForm => None,
            Cover::Image => {
                let desc = ImageDesc {
                    width: size.width,
                    height: size.height,
                    kind: ImageKind::Color,
                };
                let id = r
                    .create_image(desc)
                    .map_err(|e| format!("the cover's image: {e:?}"))?;
                r.write_image(id, TexelRect::of_image(desc), &picture(size))
                    .map_err(|e| format!("the cover's texels: {e:?}"))?;
                Some((id, desc))
            }
        };
        Ok(CoverOn {
            instance: Instance {
                raster,
                dx: 0,
                dy: 0,
                color: FILL,
                opacity: 255,
                clip: Rect::of_surface(size),
                group: 0,
            },
            image,
        })
    }

    /// Adds the cover to `frame` as its last instance.
    fn put_on(&self, frame: &mut Frame) {
        if let Some((image, desc)) = self.image {
            frame.paints.push(Paint {
                instance: frame.instances.len() as u32,
                image,
                source: TexelRect::of_image(desc),
                ax: 0,
                ay: 0,
                m: 0,
                opaque: true,
            });
        }
        frame.instances.push(self.instance);
    }
}

/// The pixels of each of `views` under `cover`, drawn by the unit's
/// reference renderer.
fn covered_reference(
    u: &BenchUnit,
    cover: Cover,
    views: &[View; 2],
    tile: TileSize,
) -> Result<Vec<Vec<u8>>, String> {
    let mut stage = Stage::new(u.reference)?;
    let on = CoverOn::new(stage.renderer().renderer(), cover, u.size)?;
    let mut want = Vec::new();
    for v in views {
        let mut built = stage.build(&u.demo, v, u.size, u.demo.background)?;
        on.put_on(&mut built.frame);
        let mut target = Target::new(u.size);
        stage
            .renderer()
            .renderer()
            .render(&built.frame, tile, &mut target)
            .map_err(|e| format!("render: {e:?}"))?;
        stage.release(&built.stale)?;
        want.push(target.into_bytes());
    }
    Ok(want)
}

/// An error unless a render that made `keys` keys and skipped `skipped`
/// left one a tile over the passes of `log`.
fn one_key_a_tile(keys: u64, skipped: u64, log: &KeyLog) -> Result<(), String> {
    let tiles: u64 = log
        .passes
        .iter()
        .map(|p| u64::from(p.band.tx1 - p.band.tx0) * u64::from(p.band.ty1 - p.band.ty0))
        .sum();
    if tiles > 0 && keys == skipped + tiles {
        Ok(())
    } else {
        Err(format!(
            "{keys} keys less {skipped} skipped in {tiles} tiles: the cover is not alone in each"
        ))
    }
}

/// The block's stage and its cover after the pixel check on views A, B, A
/// against `want`, and its items.
fn cover_check(
    u: &BenchUnit,
    cover: Cover,
    (views, want): (&[View; 2], &[Vec<u8>]),
    tile: TileSize,
) -> Result<(Checked, CoverOn), String> {
    let mut stage = Stage::new(RendererKind::Metal)?;
    let r = metal_of(&mut stage);
    r.set_probe(true)?;
    r.force_image_form(cover == Cover::FillImageForm);
    let device = r.device().retain();
    let on = CoverOn::new(r, cover, u.size)?;
    let mut steady: Vec<[u64; 4]> = Vec::new();
    for i in 0..3 {
        let at = |e: String| format!("view {}: {e}", ["A", "B"][i % 2]);
        let view = &views[i % 2];
        let edit = |f: &mut Frame| on.put_on(f);
        let (built, pixels, log) =
            draw_with(&mut stage, &u.demo, view, u.size, tile, true, &edit).map_err(at)?;
        if pixels.as_ref() != Some(&want[i % 2]) {
            return Err(at("differs from the reference".into()));
        }
        let r = metal_of(&mut stage);
        let keys: u64 = r
            .take_render_times()
            .iter()
            .map(|t| u64::from(t.keys))
            .sum();
        let skipped = r.keys_skipped();
        one_key_a_tile(keys, skipped, &log).map_err(at)?;
        if i > 0 {
            let fills = built.frame.instances.len() as u64 - 1;
            steady.push([fills, log.candidates, keys, skipped]);
        }
    }
    let r = metal_of(&mut stage);
    r.take_flush_times();
    let form = composite_form(r);
    let due = match cover {
        Cover::Fill => "plain",
        Cover::Image | Cover::FillImageForm => "image",
    };
    if form != due {
        return Err(format!("{} drawn with the {form} form", cover.name()));
    }
    let mut items: Vec<(String, String)> = [
        (
            "pixels",
            format!("{}; the cover drawn last on both", u.reference_note),
        ),
        (
            "note",
            format!(
                "move frames alternate views A and B under one cover; items are B after A, A \
                 after B; scene file {}",
                u.source
            ),
        ),
        ("cover", cover.name().to_string()),
        ("composite_form", form.to_string()),
    ]
    .map(|(k, v)| (k.to_string(), v))
    .into();
    let names = ["fills_in_view", "candidates", "keys", "keys_skipped"];
    items.extend(names.iter().enumerate().map(|(i, name)| {
        let values: Vec<String> = steady.iter().map(|f| f[i].to_string()).collect();
        (name.to_string(), values.join(","))
    }));
    Ok(((stage, device, items), on))
}

/// The `image-cover` unit `unit` (`{scene}-{W}x{H}`), as the module says.
pub(super) fn image_cover_part(h: &mut Host<'_>, unit: &str) -> Result<(), String> {
    cover_block(h, &load_unit(unit)?)
}

/// The block of `u`, checked and timed.
fn cover_block(h: &mut Host<'_>, u: &BenchUnit) -> Result<(), String> {
    let block = image_cover_block(u.name, u.dims);
    let cover = h.params.cover.unwrap_or(Cover::Fill);
    let (tile, samples) = (h.tile(), h.params.b2b_samples);
    let views = scripted_views(BenchKind::Move, u.home, u.dims)
        .ok_or_else(|| format!("{block}: no second view"))?;
    let want = covered_reference(u, cover, &views, tile)
        .map_err(|e| format!("{block}: the reference: {e}"))?;
    let ((mut stage, device, items), on) =
        cover_check(u, cover, (&views, &want), tile).map_err(|e| format!("{block}: {e}"))?;
    // The timed frames continue the alternation: view B next.
    let mut next = 1usize;
    let edit = |f: &mut Frame| on.put_on(f);
    h.block(
        block,
        Pace::B2b,
        samples,
        &device,
        &mut FrameFn(|| {
            let view = &views[next];
            next ^= 1;
            let how = (true, false);
            timed_frame_with(&mut stage, &u.demo, view, u.size, tile, how, &edit)
                .map(|(out, _)| out)
        }),
        items,
    )
}

#[cfg(test)]
mod tests {
    //! The covers over a small scene of the tests' own. What draws on the
    //! GPU runs only with `SPINEXT_REQUIRE_METAL=1`, else a skip line and a
    //! pass.

    use spinext_metal::model::band::Band;
    use spinext_metal::renderer::testing::KeyPass;

    use super::*;
    use crate::demo::frame::load_scene;
    use crate::demo::scenes::Home;
    use crate::workloads::Params;

    /// Fills, a stroke, an opacity group, a large rectangle.
    const SCENE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 80">
  <rect x="5" y="5" width="40" height="30" fill="#c03020"/>
  <path d="M 50 10 C 90 0 95 40 60 45 Z" fill="#2050c0" stroke="#000" stroke-width="2"/>
  <g opacity="0.6"><circle cx="30" cy="55" r="18" fill="#20a040"/></g>
  <rect x="-400" y="-400" width="900" height="900" fill="#e0e0e0" opacity="0.2"/>
</svg>"##;

    /// Neither side a multiple of 16, so that tiles pass the surface.
    const DIMS: (u32, u32) = (325, 203);

    fn unit() -> BenchUnit {
        let demo = load_scene("test", SCENE, Home::SceneSize, 0).unwrap();
        let home = View::home(demo.home, DIMS).unwrap();
        BenchUnit {
            name: "test",
            dims: DIMS,
            size: SurfaceSize::new(DIMS.0, DIMS.1),
            demo,
            home,
            source: "test",
            reference: RendererKind::Cpu,
            reference_note: "equal to cpu",
        }
    }

    fn views(u: &BenchUnit) -> [View; 2] {
        scripted_views(BenchKind::Move, u.home, u.dims).unwrap()
    }

    fn item<'a>(items: &'a [(String, String)], k: &str) -> &'a str {
        let found = items.iter().find(|(n, _)| n == k);
        found.map_or_else(|| panic!("no item {k}"), |(_, v)| v.as_str())
    }

    fn no_metal(test: &str) -> bool {
        let skip = std::env::var_os("SPINEXT_REQUIRE_METAL").is_none();
        if skip {
            println!("SKIPPED: {test}: SPINEXT_REQUIRE_METAL is not set");
        }
        skip
    }

    /// On `cpu`, in both views, a covered frame is the picture's bytes, or
    /// the fill's colour at every pixel: the cover hides the whole scene,
    /// which without it shows. The two fills are the same frame.
    ///
    /// Catches: a raster short of an edge; the cover under the scene; an
    /// image drawn away from (0, 0).
    #[test]
    fn a_covered_frame_shows_the_cover_alone() {
        let u = unit();
        let views = views(&u);
        let fill = FILL.to_bytes().repeat((DIMS.0 * DIMS.1) as usize);
        for (cover, all) in [
            (Cover::Fill, fill.clone()),
            (Cover::FillImageForm, fill),
            (Cover::Image, picture(u.size)),
        ] {
            let got = covered_reference(&u, cover, &views, TileSize::T16).unwrap();
            assert_eq!(got.len(), 2);
            assert!(got.iter().all(|f| *f == all), "{cover:?}");
        }
        let mut stage = Stage::new(RendererKind::Cpu).unwrap();
        let mut bare = Target::new(u.size);
        let background = u.demo.background;
        let tile = TileSize::T16;
        let built = stage.draw_into(&u.demo, &views[0], background, tile, &mut bare);
        assert_eq!(built.unwrap().frame.instances.len(), 5);
        assert!(
            bare.as_bytes()
                .chunks(4)
                .any(|p| p != &bare.as_bytes()[..4])
        );
    }

    /// The picture is opaque, of the surface's size, the same each time it
    /// is made, and neither one colour nor a repeated row.
    #[test]
    fn the_picture_is_seeded_and_opaque() {
        let size = SurfaceSize::new(64, 48);
        let p = picture(size);
        assert_eq!(p.len(), 4 * 64 * 48);
        assert_eq!(p, picture(size));
        assert!(p.chunks(4).all(|t| t[3] == 255));
        let mut rows: Vec<&[u8]> = p.chunks(4 * 64).collect();
        rows.sort_unstable();
        rows.dedup();
        assert_eq!(rows.len(), 48);
    }

    /// One key a tile over all the passes' tiles, no more and no fewer.
    ///
    /// Catches: the first pass's tiles only; a cover that hides nothing let
    /// through.
    #[test]
    fn a_key_beside_the_cover_is_an_error() {
        let pass = |ty0, ty1| KeyPass {
            band: Band {
                tx0: 0,
                ty0,
                tx1: 80,
                ty1,
            },
            candidates: 0,
            capacity: 0,
            sorted_bits: 0,
            sort_passes: 0,
        };
        let log = KeyLog {
            passes: vec![pass(0, 30), pass(30, 50)],
            ..KeyLog::default()
        };
        assert_eq!(one_key_a_tile(9_000, 5_000, &log), Ok(()));
        for skipped in [0, 4_999, 5_001] {
            assert!(one_key_a_tile(9_000, skipped, &log).is_err(), "{skipped}");
        }
        assert!(one_key_a_tile(0, 0, &KeyLog::default()).is_err());
    }

    /// Each cover's block through the host. All have one name, and equal
    /// `fills_in_view`, `candidates`, `keys` and `keys_skipped`, so
    /// `compare` sets like beside like; `cover` and `composite_form` tell
    /// them apart; without `--cover` it is the fill. Every timed frame has
    /// the rows `frame_wall`, `composite` and `gpu_cb`.
    ///
    /// Catches: the cover in the block's name; a paint that is not opaque
    /// (no key hidden: [`one_key_a_tile`]); `fill-image-form` not forced;
    /// the timed frames drawn without the cover.
    #[test]
    fn the_covers_hide_the_same_keys() {
        if no_metal("the_covers_hide_the_same_keys") {
            return;
        }
        let u = unit();
        let mut counts: Vec<Vec<String>> = Vec::new();
        for (cover, name, form) in [
            (None, "fill", "plain"),
            (Some(Cover::Fill), "fill", "plain"),
            (Some(Cover::Image), "image", "image"),
            (Some(Cover::FillImageForm), "fill-image-form", "image"),
        ] {
            let params = Params {
                b2b_samples: 2,
                cover,
                ..Params::default()
            };
            let mut h = Host::for_tests(params).unwrap();
            cover_block(&mut h, &u).unwrap();
            assert_eq!(h.blocks.len(), 1);
            let b = &h.blocks[0];
            assert_eq!(b.name, image_cover_block("test", DIMS));
            assert_eq!(item(&b.items, "cover"), name);
            assert_eq!(item(&b.items, "composite_form"), form, "{name}");
            assert_eq!(item(&b.items, "fills_in_view"), "5,5");
            assert_eq!(b.frames.len(), 2);
            for f in &b.frames {
                for row in ["frame_wall", "composite", "gpu_cb"] {
                    let v = f.rows.iter().find(|(k, _)| k == row).map(|(_, v)| *v);
                    assert!(v.is_some_and(|v| v > 0.0), "{name}: {row}: {v:?}");
                }
            }
            let of = |k: &&str| item(&b.items, k).to_string();
            counts.push(
                ["candidates", "keys", "keys_skipped"]
                    .iter()
                    .map(of)
                    .collect(),
            );
        }
        println!("candidates, keys, keys skipped: {:?}", counts[0]);
        assert!(counts.iter().all(|c| *c == counts[0]), "{counts:?}");
    }

    /// A timed frame draws the cover too: its render has the keys of the
    /// check's frame of that view.
    ///
    /// Catches: `timed_frame_with` rendering the frame it built, unedited.
    #[test]
    fn a_timed_frame_is_covered() {
        if no_metal("a_timed_frame_is_covered") {
            return;
        }
        let u = unit();
        let views = views(&u);
        let want = covered_reference(&u, Cover::Image, &views, TileSize::T16).unwrap();
        let ((mut stage, _, items), on) =
            cover_check(&u, Cover::Image, (&views, &want), TileSize::T16).unwrap();
        let edit = |f: &mut Frame| on.put_on(f);
        let how = (true, false);
        let tile = TileSize::T16;
        for view in [&views[1], &views[0]] {
            let (_, built) =
                timed_frame_with(&mut stage, &u.demo, view, u.size, tile, how, &edit).unwrap();
            assert_eq!(built.frame.instances.len(), 6);
            assert_eq!(built.frame.paints.len(), 1);
        }
        let skipped = metal_of(&mut stage).keys_skipped().to_string();
        assert_eq!(
            item(&items, "keys_skipped").split(',').nth(1),
            Some(&*skipped)
        );
    }
}
