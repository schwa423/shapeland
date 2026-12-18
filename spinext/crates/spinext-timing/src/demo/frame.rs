// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! From a view to a frame (design/013, "From a view to a frame"), macOS
//! only (it needs the renderers' crates): a scene loaded by the corpus
//! loader and anchored ([`load_scene`]), and the frame builder
//! ([`build_frame`]), generic over the renderer so that tests draw the
//! same frame with `cpu` and `metal` without a window.
//!
//! Each fill is prepared with M = L and its path, already relative to
//! its anchor, shifted by L⁻¹·f; each instance is placed at offset d.
//! A raster is kept per (fill, L, f) compared bit for bit, so a move
//! frame prepares nothing; a raster no longer used is returned to the
//! caller, which releases it after the new frame is issued.

use std::collections::{BTreeMap, HashMap};

use spinext_core::{
    Color, Fill, Frame, Group, GroupClip, Instance, PreparedFill, RasterId, Rect, Renderer,
    SurfaceSize, Transform,
};
use spinext_testkit::corpus::{self, ClipPaths};
use spinext_testkit::scene::{FillId, SceneDesc, anchor_fills, from_corpus, map_points};

use super::scenes::{Home, stroke_tolerance};
use super::view::{View, place};

/// A scene as the demo draws it: the corpus loader's fills, each
/// anchored, with its home rectangle.
#[derive(Clone, Debug)]
pub struct DemoScene {
    /// The scene's name.
    pub name: String,
    /// The fills (paths relative to their anchors, identity transforms)
    /// and the frame naming them, as `from_corpus` makes it.
    pub desc: SceneDesc,
    /// Each fill's anchor a, scene units.
    pub anchors: BTreeMap<FillId, [f64; 2]>,
    /// The home rectangle (x0, y0, x1, y1), scene units.
    pub home: [f64; 4],
    /// The stroke outlines' level ([`super::scenes::stroke_level`]).
    pub level: i32,
}

/// Loads the SVG document `text` as the scene `name`: the corpus loader
/// with strokes outlined at `level`'s tolerance and `clip-path`s mapped
/// where exact, `from_corpus`, then every fill anchored.
pub fn load_scene(name: &str, text: &str, home: Home, level: i32) -> Result<DemoScene, String> {
    let scene =
        corpus::load_svg_str_with_tolerance(text, None, ClipPaths::Map, stroke_tolerance(level))
            .map_err(|e| format!("scene {name}: {e}"))?;
    let mut desc = from_corpus(&scene);
    let anchors = anchor_fills(&mut desc)
        .into_iter()
        .map(|(id, a)| (id, [a.x, a.y]))
        .collect();
    let home = match home {
        Home::SceneSize => [0.0, 0.0, f64::from(scene.width), f64::from(scene.height)],
        Home::Rect(r) => r,
    };
    Ok(DemoScene {
        name: name.to_string(),
        desc,
        anchors,
        home,
        level,
    })
}

/// A raster's key: its fill, L and phase, bit for bit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Key {
    fill: FillId,
    l: [u64; 4],
    phase: [u64; 2],
}

/// The rasters the frames hold, by key.
#[derive(Debug, Default)]
pub struct RasterCache {
    rasters: HashMap<Key, RasterId>,
}

impl RasterCache {
    /// An empty cache.
    pub fn new() -> RasterCache {
        RasterCache::default()
    }

    /// How many rasters it holds.
    pub fn len(&self) -> usize {
        self.rasters.len()
    }

    /// Whether it holds none.
    pub fn is_empty(&self) -> bool {
        self.rasters.is_empty()
    }

    /// Empties it, returning every raster, for the caller to release
    /// (when the scene's fills are replaced).
    pub fn take_all(&mut self) -> Vec<RasterId> {
        self.rasters.drain().map(|(_, id)| id).collect()
    }
}

/// A frame built for a view.
#[derive(Clone, Debug)]
pub struct Built {
    /// The frame, damage over the whole surface.
    pub frame: Frame,
    /// Fills prepared and rasterized for it.
    pub prepared: usize,
    /// Rasters the frame no longer uses: release them after the frame is
    /// issued.
    pub stale: Vec<RasterId>,
}

/// A placement's offset as R12's i32, or an error naming `what`.
fn offset_i32(d: [i64; 2], what: &str) -> Result<(i32, i32), String> {
    match (i32::try_from(d[0]), i32::try_from(d[1])) {
        (Ok(x), Ok(y)) => Ok((x, y)),
        _ => Err(format!("{what}: offset {d:?} out of range")),
    }
}

/// Builds the frame of `scene` under `view` on a surface of `size` with
/// `background`, rasterizing with `renderer` the fills `cache` lacks:
/// every instance and group clip of the scene's frame is placed
/// ([`place`]) at its fill's anchor plus its own offset; a (fill, L,
/// phase) the cache lacks is prepared (M = L, the path shifted by
/// L⁻¹·f) and all of them rasterized in one `rasterize_all`. Bench-scene
/// instances clip to the whole surface. On success the cache holds the
/// frame's rasters only, and [`Built::stale`] the others; on an error
/// (an offset out of range, a fill R17 refuses, a batch the renderer
/// refuses) the cache and the renderer are as they were.
pub fn build_frame<R: Renderer + ?Sized>(
    scene: &DemoScene,
    view: &View,
    size: SurfaceSize,
    background: Color,
    renderer: &mut R,
    cache: &mut RasterCache,
) -> Result<Built, String> {
    let m = view.matrix();
    let l = [m[0][0], m[0][1], m[1][0], m[1][1]].map(f64::to_bits);
    let mut wanted: Vec<Key> = Vec::new();
    let mut index: HashMap<Key, usize> = HashMap::new();
    let mut fresh: Vec<PreparedFill> = Vec::new();
    let mut fresh_keys: Vec<Key> = Vec::new();
    // Places `fill` at its anchor plus (dx, dy); its key's index in
    // `wanted` and its offset.
    let mut placed =
        |fill: FillId, dx: i32, dy: i32, what: &str| -> Result<(usize, (i32, i32)), String> {
            let a = scene
                .anchors
                .get(&fill)
                .ok_or_else(|| format!("{what}: no anchor for {fill}"))?;
            let f = scene
                .desc
                .fills
                .get(&fill)
                .ok_or_else(|| format!("{what}: no {fill}"))?;
            if f.transform != Transform::IDENTITY {
                return Err(format!(
                    "{what}: {fill} has a transform; the demo's fills have none"
                ));
            }
            let p = place(view, [a[0] + f64::from(dx), a[1] + f64::from(dy)])
                .ok_or_else(|| format!("{what}: no placement for {fill}"))?;
            let key = Key {
                fill,
                l,
                phase: p.phase.map(f64::to_bits),
            };
            let k = match index.get(&key) {
                Some(&k) => k,
                None => {
                    if !cache.rasters.contains_key(&key) {
                        let s = view.inverse_linear(p.phase);
                        let path = map_points(&f.path, |q| {
                            spinext_core::Point::new(q.x + s[0], q.y + s[1])
                        });
                        let fill = Fill {
                            path,
                            rule: f.rule,
                            transform: Transform::new(m[0][0], m[0][1], m[1][0], m[1][1]),
                        };
                        fresh.push(
                            spinext_core::prepare(&fill).map_err(|e| format!("{what}: {e:?}"))?,
                        );
                        fresh_keys.push(key);
                    }
                    index.insert(key, wanted.len());
                    wanted.push(key);
                    wanted.len() - 1
                }
            };
            Ok((k, offset_i32(p.offset, what)?))
        };
    let mut instances = Vec::with_capacity(scene.desc.frame.instances.len());
    for (n, inst) in scene.desc.frame.instances.iter().enumerate() {
        let (k, (dx, dy)) = placed(inst.fill, inst.dx, inst.dy, &format!("instance {n}"))?;
        instances.push((k, inst, dx, dy));
    }
    let mut groups = Vec::with_capacity(scene.desc.frame.groups.len());
    for (n, g) in scene.desc.frame.groups.iter().enumerate() {
        let clip = match g.clip {
            Some(c) => {
                let fill = FillId(c.raster.0);
                Some(placed(fill, c.dx, c.dy, &format!("group {}", n + 1))?)
            }
            None => None,
        };
        groups.push((g, clip));
    }
    let prepared = fresh.len();
    let ids = renderer
        .rasterize_all(&fresh)
        .map_err(|e| format!("rasterize: {e:?}"))?;
    let mut new_ids: HashMap<Key, RasterId> = fresh_keys.into_iter().zip(ids).collect();
    let mut kept: HashMap<Key, RasterId> = HashMap::with_capacity(wanted.len());
    for key in &wanted {
        let id = match cache.rasters.remove(key) {
            Some(id) => id,
            None => new_ids.remove(key).expect("a raster for every fresh key"),
        };
        kept.insert(*key, id);
    }
    let stale = std::mem::replace(&mut cache.rasters, kept)
        .into_values()
        .collect();
    let raster = |k: usize| cache.rasters[&wanted[k]];
    let surface = Rect::of_surface(size);
    let frame = Frame {
        size,
        background,
        instances: instances
            .into_iter()
            .map(|(k, inst, dx, dy)| Instance {
                raster: raster(k),
                dx,
                dy,
                color: inst.color,
                opacity: inst.opacity,
                clip: surface,
                group: inst.group,
            })
            .collect(),
        groups: groups
            .into_iter()
            .map(|(g, clip)| Group {
                parent: g.parent,
                opacity: g.opacity,
                clip: clip.map(|(k, (dx, dy))| GroupClip {
                    raster: raster(k),
                    dx,
                    dy,
                }),
            })
            .collect(),
        damage: vec![surface],
    };
    Ok(Built {
        frame,
        prepared,
        stale,
    })
}

#[cfg(test)]
mod tests {
    //! Mutation, run and restored (D-19): `build_frame` preparing the
    //! path without its shift by L⁻¹·f (`q.x + 0.0 * s[0]`, likewise y):
    //! caught by `anchored_rectangle_draws_as_unanchored`.

    use super::*;
    use spinext_core::{Target, TileSize};
    use spinext_cpu::CpuRenderer;

    /// A snippet scene written for the tests: fills, a stroke with a fill
    /// on one path, an opacity group, an arc.
    pub(crate) const SNIPPET: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 80">
  <rect x="5" y="5" width="40" height="30" fill="#c03020"/>
  <path d="M 50 10 C 90 0 95 40 60 45 Z" fill="#2050c0" stroke="#000" stroke-width="2"/>
  <g opacity="0.6">
    <circle cx="30" cy="55" r="18" fill="#20a040"/>
    <path d="M 10 70 L 90 60" stroke="#804000" stroke-width="3" stroke-linecap="round"/>
  </g>
  <path d="M 60 70 A 15 8 30 1 1 85 72" fill="none" stroke="#6000a0" stroke-width="1.5"/>
</svg>"##;

    pub(crate) const SIZE: SurfaceSize = SurfaceSize::new(320, 200);

    pub(crate) fn snippet() -> DemoScene {
        load_scene("snippet", SNIPPET, Home::SceneSize, 1).unwrap()
    }

    /// The views the GPU test draws: home, a zoom of 1.7, a rotation of
    /// 30°, a fractional translation, all three together.
    pub(crate) fn views(scene: &DemoScene) -> Vec<(&'static str, View)> {
        let home = View::home(scene.home, (SIZE.width, SIZE.height)).unwrap();
        let c = [160.0, 100.0];
        let mut zoom = home;
        zoom.zoom_about(1.7, [101.3, 37.9]);
        let mut rot = home;
        rot.rotate_about(30f64.to_radians(), c);
        let mut frac = home;
        frac.frac = [0.3125, -0.21];
        let mut all = zoom;
        all.rotate_about(-30f64.to_radians(), [40.0, 170.0]);
        all.frac = [-0.4, 0.15];
        vec![
            ("home", home),
            ("zoom 1.7", zoom),
            ("rotation 30", rot),
            ("fractional translation", frac),
            ("all", all),
        ]
    }

    pub(crate) fn cpu_frame(
        r: &mut CpuRenderer,
        scene: &DemoScene,
        view: &View,
        cache: &mut RasterCache,
    ) -> (Vec<u8>, Built) {
        let built = build_frame(scene, view, SIZE, Color::WHITE, r, cache).unwrap();
        let mut target = Target::new(SIZE);
        r.render(&built.frame, TileSize::T16, &mut target).unwrap();
        for id in &built.stale {
            r.release(*id).unwrap();
        }
        (target.into_bytes(), built)
    }

    /// The anchored scene under the home view draws what the corpus
    /// loader's scene draws at the same scale, where both are exact: a
    /// rectangle with whole-pixel edges under a whole scale.
    #[test]
    fn anchored_rectangle_draws_as_unanchored() {
        let text = r##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="40">
            <rect x="3" y="5" width="20" height="17" fill="#c03020"/>
            <rect x="30.25" y="9.5" width="11" height="20.75" fill="#2050c0" opacity="0.5"/>
            </svg>"##;
        let scene = load_scene("rects", text, Home::SceneSize, 0).unwrap();
        let mut r = CpuRenderer::new();
        let view = View::new(1.0, 0.0, [0.0, 0.0]).unwrap();
        let built = build_frame(
            &scene,
            &view,
            SurfaceSize::new(64, 40),
            Color::TRANSPARENT,
            &mut r,
            &mut RasterCache::new(),
        )
        .unwrap();
        let mut got = Target::new(SurfaceSize::new(64, 40));
        r.render(&built.frame, TileSize::T16, &mut got).unwrap();
        let plain = from_corpus(&corpus::load_svg_str(text, None).unwrap());
        let mut want = Target::new(SurfaceSize::new(64, 40));
        let ids = r
            .rasterize_all(
                &plain
                    .fills
                    .values()
                    .map(|f| spinext_core::prepare(f).unwrap())
                    .collect::<Vec<_>>(),
            )
            .unwrap();
        let map = plain.fills.keys().copied().zip(ids).collect();
        r.render(&plain.to_frame(&map).unwrap(), TileSize::T16, &mut want)
            .unwrap();
        assert!(got.as_bytes() == want.as_bytes());
    }

    /// A whole-pixel pan prepares nothing, keeps every raster, and moves
    /// the pixels by the pan; a zoom prepares every fill again and
    /// releases the old rasters.
    #[test]
    fn a_whole_pixel_pan_moves_the_pixels() {
        let scene = snippet();
        let mut r = CpuRenderer::new();
        let mut cache = RasterCache::new();
        for (name, view) in views(&scene) {
            let (a, first) = cpu_frame(&mut r, &scene, &view, &mut cache);
            assert!(first.prepared > 0, "{name}");
            let mut moved = view;
            moved.pan_whole([7, -3]);
            let (b, second) = cpu_frame(&mut r, &scene, &moved, &mut cache);
            assert_eq!((second.prepared, second.stale.len()), (0, 0), "{name}");
            let (w, h) = (SIZE.width as usize, SIZE.height as usize);
            for y in 3..h {
                for x in 0..w - 7 {
                    let (i, j) = (4 * (y * w + x), 4 * ((y - 3) * w + x + 7));
                    assert_eq!(a[i..i + 4], b[j..j + 4], "{name} at ({x}, {y})");
                }
            }
            let mut zoomed = view;
            zoomed.zoom_about(1.01, [0.0, 0.0]);
            let n = cache.len();
            let (_, third) = cpu_frame(&mut r, &scene, &zoomed, &mut cache);
            assert_eq!((third.prepared, third.stale.len()), (n, n), "{name}");
        }
    }

    /// A fill R17 refuses gives an error and leaves the cache and the
    /// renderer as they were.
    #[test]
    fn an_invalid_fill_is_an_error() {
        let scene = snippet();
        let mut r = CpuRenderer::new();
        let mut cache = RasterCache::new();
        let home = View::home(scene.home, (SIZE.width, SIZE.height)).unwrap();
        cpu_frame(&mut r, &scene, &home, &mut cache);
        let n = cache.len();
        let mut deep = home;
        deep.zoom_about(1e5, [160.0, 100.0]);
        let e = build_frame(&scene, &deep, SIZE, Color::WHITE, &mut r, &mut cache).unwrap_err();
        assert!(
            e.contains("ControlPoint") || e.contains("OutOfRange"),
            "{e}"
        );
        assert_eq!(cache.len(), n);
        let (_, again) = cpu_frame(&mut r, &scene, &home, &mut cache);
        assert_eq!(again.prepared, 0);
    }

    /// Tiger, when its file is present and checks (else a skip line and
    /// a pass): 182 fills (130 fills, 52 stroke outlines) in one group, a
    /// home rectangle of 200 × 200 units, the home view at 4 px per unit
    /// (stroke level 1), and its frame built by `cpu` with every fill
    /// prepared.
    #[test]
    fn tiger_loads_when_present() {
        use super::super::scenes::{TIGER, read_checked, stroke_level, workspace_root};
        let path = workspace_root().join(TIGER.path);
        let bytes = match read_checked(&TIGER, &path) {
            Ok(b) => b,
            Err(e) => {
                println!("SKIPPED: tiger_loads_when_present: {e}");
                return;
            }
        };
        let text = String::from_utf8(bytes).unwrap();
        let size = SurfaceSize::new(1280, 800);
        let first = load_scene("tiger", &text, TIGER.home, 0).unwrap();
        assert_eq!(first.home, [0.0, 0.0, 200.0, 200.0]);
        let home = View::home(first.home, (size.width, size.height)).unwrap();
        assert_eq!((home.scale, stroke_level(home.scale)), (4.0, 1));
        let scene = load_scene("tiger", &text, TIGER.home, 1).unwrap();
        assert_eq!(scene.desc.fills.len(), 182);
        assert_eq!(scene.desc.frame.instances.len(), 182);
        // design/013 says no groups; `usvg` keeps the file's `g` as one,
        // of opacity 255 and no clip, holding every fill.
        let groups: Vec<_> = scene
            .desc
            .frame
            .groups
            .iter()
            .map(|g| (g.parent, g.opacity, g.clip))
            .collect();
        assert_eq!(groups, vec![(0, 255, None)]);
        assert!(scene.desc.frame.instances.iter().all(|i| i.group == 1));
        let mut r = CpuRenderer::new();
        let built = build_frame(
            &scene,
            &home,
            size,
            Color::WHITE,
            &mut r,
            &mut RasterCache::new(),
        )
        .unwrap();
        assert_eq!(built.prepared, 182);
        let mut target = Target::new(size);
        r.render(&built.frame, TileSize::T16, &mut target).unwrap();
        assert!(
            target
                .as_bytes()
                .chunks(4)
                .any(|p| p != [255, 255, 255, 255])
        );
    }

    /// The snippet scene through the frame builder, `metal` equal to
    /// `cpu` byte for byte under each view; GPU, only with
    /// `SPINEXT_REQUIRE_METAL=1` (otherwise a skip line and a pass).
    #[test]
    fn gpu_snippet_frames_equal_cpu() {
        if std::env::var_os("SPINEXT_REQUIRE_METAL").is_none() {
            println!("SKIPPED: gpu_snippet_frames_equal_cpu: SPINEXT_REQUIRE_METAL is not set");
            return;
        }
        let scene = snippet();
        let mut cpu = CpuRenderer::new();
        let mut metal = spinext_metal::renderer::MetalRenderer::new().expect("a Metal device");
        let (mut cpu_cache, mut metal_cache) = (RasterCache::new(), RasterCache::new());
        for (name, view) in views(&scene) {
            let (want, built) = cpu_frame(&mut cpu, &scene, &view, &mut cpu_cache);
            assert!(
                want.chunks(4).any(|p| p != [255, 255, 255, 255]),
                "{name}: blank"
            );
            let got = build_frame(
                &scene,
                &view,
                SIZE,
                Color::WHITE,
                &mut metal,
                &mut metal_cache,
            )
            .unwrap();
            assert_eq!(got.prepared, built.prepared, "{name}");
            let token = metal
                .render_in_place(&got.frame, TileSize::T16, &got.frame.damage)
                .unwrap();
            let pixels = token.pixels();
            for id in got.stale {
                metal.release(id).unwrap();
            }
            if pixels != want {
                let i = pixels.iter().zip(&want).position(|(a, b)| a != b).unwrap();
                panic!("{name}: metal differs from cpu at pixel {}", i / 4);
            }
        }
    }
}
