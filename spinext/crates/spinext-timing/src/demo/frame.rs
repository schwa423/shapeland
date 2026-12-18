// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! From a view to a frame (design/013, "From a view to a frame"), macOS
//! only (it needs the renderers' crates): a scene loaded by the corpus
//! loader and anchored ([`load_scene`]), a multi-app scene anchored
//! ([`multiapp_scene`]), the frame builder ([`build_frame`]), generic
//! over the renderer so that tests draw the same frame with `cpu`,
//! `simd` and `metal` without a window, and the renderer the demo holds
//! with its rasters ([`Stage`]): a switch drops the old renderer with its
//! rasters, and `cpu` and `simd` draw into a [`Target`]
//! ([`Stage::draw_into`]).
//!
//! Each fill is prepared with M = L and its path, already relative to
//! its anchor, shifted by L⁻¹·f; each instance is placed at offset d.
//! A raster is kept per (fill, L, f) compared bit for bit, so a move
//! frame prepares nothing; a raster no longer used is returned to the
//! caller, which releases it after the new frame is issued. A multi-app
//! instance clips to its window rectangle mapped by the view and rounded
//! ([`window_clip`]); a bench-scene instance to the whole surface.

use std::collections::{BTreeMap, HashMap};

use spinext_core::{
    Color, Fill, Frame, Group, GroupClip, Instance, PreparedFill, RasterId, Rect, Renderer,
    SurfaceSize, Target, TileSize, Transform,
};
use spinext_cpu::CpuRenderer;
use spinext_metal::renderer::MetalRenderer;
use spinext_metal::renderer::testing::Hooks;
use spinext_simd::SimdRenderer;
use spinext_testkit::corpus::{self, ClipPaths};
use spinext_testkit::multiapp::{Config, Granularity, MultiApp};
use spinext_testkit::scene::{FillId, SceneDesc, anchor_fills, from_corpus, map_points};

use super::scenes::{Home, MultiAppKind, stroke_tolerance};
use super::view::{RendererKind, View, map_clip, place};

/// What a scene's instances clip to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clips {
    /// The whole surface (the bench scenes).
    Surface,
    /// Each instance's own rectangle, a window's at the home view, mapped
    /// by the view ([`window_clip`]): the multi-app scenes.
    Windows,
}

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
    /// The stroke outlines' level ([`super::scenes::stroke_level`]); 0
    /// for a scene without strokes to remake.
    pub level: i32,
    /// What its instances clip to.
    pub clips: Clips,
    /// The background the window draws it on.
    pub background: Color,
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
        clips: Clips::Surface,
        background: Color::WHITE,
    })
}

/// The multi-app scene of `kind` on a surface of `size`, as the stage
/// blocks build it (`workloads/stages.rs` `multiapp`: synthetic glyphs,
/// square windows, no file), every fill anchored; its home rectangle is
/// the surface, so its home view is the identity, and its instances clip
/// to their windows ([`Clips::Windows`]).
pub fn multiapp_scene(
    name: &str,
    kind: MultiAppKind,
    size: SurfaceSize,
) -> Result<DemoScene, String> {
    let granularity = match kind {
        MultiAppKind::Glyph => Granularity::Glyph,
        MultiAppKind::Line => Granularity::Line,
        MultiAppKind::Paragraph => Granularity::Paragraph,
    };
    let mut app = MultiApp::new(Config {
        size,
        granularity,
        ..Config::default()
    })
    .map_err(|e| format!("scene {name}: {e:?}"))?;
    let mut desc = app.scene().0;
    let anchors = anchor_fills(&mut desc)
        .into_iter()
        .map(|(id, a)| (id, [a.x, a.y]))
        .collect();
    let background = desc.frame.background;
    Ok(DemoScene {
        name: name.to_string(),
        desc,
        anchors,
        home: [0.0, 0.0, f64::from(size.width), f64::from(size.height)],
        level: 0,
        clips: Clips::Windows,
        background,
    })
}

/// A multi-app instance's clip `clip` (its window's rectangle at the home
/// view) under `view` on a surface of `size`: [`map_clip`], each edge
/// then clamped to the surface (which leaves the pixels it covers there
/// unchanged and keeps it within R7's range). `None` for a view with a
/// rotation or a shear, which a multi-app scene refuses.
pub fn window_clip(view: &View, clip: Rect, size: SurfaceSize) -> Option<Rect> {
    let r = map_clip(view, [clip.x0, clip.y0, clip.x1, clip.y1].map(i64::from))?;
    let (w, h) = (i64::from(size.width), i64::from(size.height));
    let c = |v: i64, hi: i64| v.clamp(0, hi) as i32;
    Some(Rect::new(c(r[0], w), c(r[1], h), c(r[2], w), c(r[3], h)))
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
/// instances clip to the whole surface, multi-app ones to their window
/// rectangles mapped ([`window_clip`]). On success the cache holds the
/// frame's rasters only, and [`Built::stale`] the others; on an error
/// (an offset out of range, a fill R17 refuses, a multi-app scene under a
/// rotation or shear, a batch the renderer refuses) the cache and the renderer are as they were.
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
    let surface = Rect::of_surface(size);
    let mut instances = Vec::with_capacity(scene.desc.frame.instances.len());
    for (n, inst) in scene.desc.frame.instances.iter().enumerate() {
        let (k, (dx, dy)) = placed(inst.fill, inst.dx, inst.dy, &format!("instance {n}"))?;
        let clip = match scene.clips {
            Clips::Surface => surface,
            Clips::Windows => window_clip(view, inst.clip, size).ok_or_else(|| {
                format!(
                    "instance {n}: a multi-app scene takes pans and zoom only, not rotation                      or shear"
                )
            })?,
        };
        instances.push((k, inst, dx, dy, clip));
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
    let frame = Frame {
        size,
        background,
        instances: instances
            .into_iter()
            .map(|(k, inst, dx, dy, clip)| Instance {
                raster: raster(k),
                dx,
                dy,
                color: inst.color,
                opacity: inst.opacity,
                clip,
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

/// One of the demo's renderers.
pub enum DemoRenderer {
    /// `spinext-cpu`.
    Cpu(CpuRenderer),
    /// `spinext-simd`.
    Simd(SimdRenderer),
    /// `spinext-metal`, its stage probe off.
    Metal(Box<MetalRenderer>),
}

impl DemoRenderer {
    /// A new renderer of `kind`, holding no rasters; `metal` fails without
    /// a Metal device.
    pub fn new(kind: RendererKind) -> Result<DemoRenderer, String> {
        Ok(match kind {
            RendererKind::Cpu => DemoRenderer::Cpu(CpuRenderer::new()),
            RendererKind::Simd => DemoRenderer::Simd(SimdRenderer::new()),
            RendererKind::Metal => {
                let mut r = MetalRenderer::new().ok_or("no Metal device")?;
                r.set_probe(false)?;
                DemoRenderer::Metal(Box::new(r))
            }
        })
    }

    /// Its kind.
    pub fn kind(&self) -> RendererKind {
        match self {
            DemoRenderer::Cpu(_) => RendererKind::Cpu,
            DemoRenderer::Simd(_) => RendererKind::Simd,
            DemoRenderer::Metal(_) => RendererKind::Metal,
        }
    }

    /// It as a [`Renderer`].
    pub fn renderer(&mut self) -> &mut dyn Renderer {
        match self {
            DemoRenderer::Cpu(r) => r,
            DemoRenderer::Simd(r) => r,
            DemoRenderer::Metal(r) => r.as_mut(),
        }
    }
}

/// The renderer the demo draws with and the rasters it holds for the
/// frames (design/013, "Renderers and presentation": one renderer at a
/// time; a switch drops the old one with its rasters and makes every
/// raster again).
pub struct Stage {
    renderer: DemoRenderer,
    cache: RasterCache,
}

impl Stage {
    /// A stage on a new renderer of `kind`.
    pub fn new(kind: RendererKind) -> Result<Stage, String> {
        Ok(Stage {
            renderer: DemoRenderer::new(kind)?,
            cache: RasterCache::new(),
        })
    }

    /// The renderer's kind.
    pub fn kind(&self) -> RendererKind {
        self.renderer.kind()
    }

    /// The renderer.
    pub fn renderer(&mut self) -> &mut DemoRenderer {
        &mut self.renderer
    }

    /// The rasters the last frame kept.
    pub fn cache(&self) -> &RasterCache {
        &self.cache
    }

    /// Switches to a new renderer of `kind`, even of the same kind: the
    /// new one is made first (on failure nothing changes), then the old
    /// one is dropped with every raster it held and the cache emptied, so
    /// the next frame rasterizes every fill again on the new one.
    pub fn switch(&mut self, kind: RendererKind) -> Result<(), String> {
        let next = DemoRenderer::new(kind)?;
        self.renderer = next;
        self.cache = RasterCache::new();
        Ok(())
    }

    /// Releases every raster the cache holds (the scene's fills are being
    /// replaced); the first release error, after trying them all.
    pub fn clear(&mut self) -> Result<(), String> {
        let ids = self.cache.take_all();
        self.release(&ids)
    }

    /// Releases `ids`; the first error, after trying them all.
    pub fn release(&mut self, ids: &[RasterId]) -> Result<(), String> {
        let r = self.renderer.renderer();
        let mut first = Ok(());
        for id in ids {
            if let Err(e) = r.release(*id)
                && first.is_ok()
            {
                first = Err(format!("release: {e:?}"));
            }
        }
        first
    }

    /// [`build_frame`] on this stage's renderer and rasters.
    pub fn build(
        &mut self,
        scene: &DemoScene,
        view: &View,
        size: SurfaceSize,
        background: Color,
    ) -> Result<Built, String> {
        build_frame(
            scene,
            view,
            size,
            background,
            self.renderer.renderer(),
            &mut self.cache,
        )
    }

    /// The frame of `scene` under `view` drawn by `cpu` or `simd` into
    /// `target` (whose size is the frame's) at tile size `tile`: built,
    /// rendered, then its stale rasters released. On `metal`, an error:
    /// it renders in place. On a render error the target is unchanged
    /// (R7), the frame's rasters stay in the cache and the stale ones are
    /// released.
    pub fn draw_into(
        &mut self,
        scene: &DemoScene,
        view: &View,
        background: Color,
        tile: TileSize,
        target: &mut Target,
    ) -> Result<Built, String> {
        if self.kind() == RendererKind::Metal {
            return Err("metal renders in place, not into a target".into());
        }
        let built = self.build(scene, view, target.size(), background)?;
        let rendered = self
            .renderer
            .renderer()
            .render(&built.frame, tile, target)
            .map_err(|e| format!("render: {e:?}"));
        let released = self.release(&built.stale);
        rendered?;
        released?;
        Ok(built)
    }
}

#[cfg(test)]
mod tests {
    //! Mutation, run and restored (D-19): `build_frame` preparing the
    //! path without its shift by L⁻¹·f (`q.x + 0.0 * s[0]`, likewise y):
    //! caught by `anchored_rectangle_draws_as_unanchored`. `Stage::switch`
    //! keeping the old cache: caught by `a_switch_drops_the_rasters`.

    use super::*;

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

    /// The views dm2's renderer tests draw: dm1's, a shear of 0.3 about
    /// the centre, and a shear with a fractional translation and a
    /// rotation.
    fn sheared_views(scene: &DemoScene) -> Vec<(&'static str, View)> {
        let mut v = views(scene);
        let home = View::home(scene.home, (SIZE.width, SIZE.height)).unwrap();
        let mut shear = home;
        assert!(shear.shear_about(0.3, [160.0, 100.0]));
        let mut mixed = shear;
        mixed.rotate_about(0.4, [100.0, 50.0]);
        mixed.zoom_about(1.3, [200.0, 120.0]);
        mixed.frac = [0.37, -0.11];
        v.push(("shear 0.3", shear));
        v.push(("shear, rotation, zoom, fraction", mixed));
        v
    }

    /// Draws `view` on `stage` into a fresh target of `size`.
    fn staged(
        stage: &mut Stage,
        scene: &DemoScene,
        view: &View,
        size: SurfaceSize,
    ) -> (Vec<u8>, Built) {
        let mut target = Target::new(size);
        let built = stage
            .draw_into(scene, view, scene.background, TileSize::T8, &mut target)
            .unwrap();
        (target.into_bytes(), built)
    }

    /// The snippet through [`Stage::draw_into`]: `simd` equal to `cpu`
    /// byte for byte under the identity-scale home, a zoom of 1.7, a
    /// rotation of 30°, a fractional translation, a shear of 0.3 and all
    /// of them, and after a whole-pixel pan of each (a move frame).
    #[test]
    fn simd_snippet_frames_equal_cpu() {
        let scene = snippet();
        let mut cpu = Stage::new(RendererKind::Cpu).unwrap();
        let mut simd = Stage::new(RendererKind::Simd).unwrap();
        for (name, view) in sheared_views(&scene) {
            let mut panned = view;
            assert!(panned.pan_whole([4, -3]));
            for v in [view, panned] {
                let (want, a) = staged(&mut cpu, &scene, &v, SIZE);
                let (got, b) = staged(&mut simd, &scene, &v, SIZE);
                assert!(
                    want.chunks(4).filter(|p| *p != [255; 4]).count() > 500,
                    "{name}"
                );
                assert_eq!(a.prepared, b.prepared, "{name}");
                assert!(got == want, "{name}: simd differs from cpu");
            }
        }
    }

    /// A renderer switch drops the old renderer with its rasters: the
    /// cache is empty after it and the next frame prepares every fill
    /// again, drawing the same bytes; a scene's `clear` empties it too.
    #[test]
    fn a_switch_drops_the_rasters() {
        let scene = snippet();
        let home = View::home(scene.home, (SIZE.width, SIZE.height)).unwrap();
        let mut stage = Stage::new(RendererKind::Cpu).unwrap();
        let (first, a) = staged(&mut stage, &scene, &home, SIZE);
        let n = stage.cache().len();
        assert!(n > 0 && a.prepared == n);
        let (_, again) = staged(&mut stage, &scene, &home, SIZE);
        assert_eq!(again.prepared, 0);
        for kind in [RendererKind::Simd, RendererKind::Cpu, RendererKind::Cpu] {
            stage.switch(kind).unwrap();
            assert_eq!(stage.kind(), kind);
            assert!(stage.cache().is_empty());
            let (bytes, b) = staged(&mut stage, &scene, &home, SIZE);
            assert_eq!(b.prepared, n);
            assert!(bytes == first);
        }
        stage.clear().unwrap();
        assert!(stage.cache().is_empty());
        let (_, c) = staged(&mut stage, &scene, &home, SIZE);
        assert_eq!(c.prepared, n);
    }

    const MULTI: SurfaceSize = SurfaceSize::new(1280, 800);

    /// A multi-app scene's frame: at home (the identity) each instance
    /// clips to its own window rectangle within the surface; under a zoom
    /// of 2 about the origin, to that rectangle doubled and clamped;
    /// under a rotation or a shear, an error with the cache unchanged.
    #[test]
    fn multiapp_clips_are_mapped() {
        let scene = multiapp_scene("glyph", MultiAppKind::Glyph, MULTI).unwrap();
        assert_eq!(scene.clips, Clips::Windows);
        let home = View::home(scene.home, (MULTI.width, MULTI.height)).unwrap();
        assert_eq!(home, View::new(1.0, 0.0, [0.0, 0.0]).unwrap());
        let mut r = CpuRenderer::new();
        let mut cache = RasterCache::new();
        let built =
            build_frame(&scene, &home, MULTI, scene.background, &mut r, &mut cache).unwrap();
        let surface = Rect::of_surface(MULTI);
        let mut windows = 0;
        for (got, inst) in built
            .frame
            .instances
            .iter()
            .zip(&scene.desc.frame.instances)
        {
            let c = inst.clip;
            let want = Rect::new(
                c.x0.clamp(0, 1280),
                c.y0.clamp(0, 800),
                c.x1.clamp(0, 1280),
                c.y1.clamp(0, 800),
            );
            assert_eq!(got.clip, want);
            windows += usize::from(c != surface);
        }
        assert!(windows > 100, "{windows} instances clip to a window");
        let mut zoom = home;
        zoom.zoom_about(2.0, [0.0, 0.0]);
        let z = build_frame(&scene, &zoom, MULTI, scene.background, &mut r, &mut cache).unwrap();
        for (got, inst) in z.frame.instances.iter().zip(&scene.desc.frame.instances) {
            let c = inst.clip;
            let d = |v: i32, hi: i32| (2 * v).clamp(0, hi);
            assert_eq!(
                got.clip,
                Rect::new(d(c.x0, 1280), d(c.y0, 800), d(c.x1, 1280), d(c.y1, 800))
            );
        }
        let n = cache.len();
        let mut rot = zoom;
        rot.rotate_about(0.01, [640.0, 400.0]);
        let mut sh = zoom;
        sh.shear_about(0.05, [640.0, 400.0]);
        for v in [rot, sh] {
            let e =
                build_frame(&scene, &v, MULTI, scene.background, &mut r, &mut cache).unwrap_err();
            assert!(e.contains("pans and zoom only"), "{e}");
            assert_eq!(cache.len(), n);
        }
    }

    /// The multi-app views the renderer tests draw: a zoom of 1.7 about a
    /// point, then a whole-pixel pan of it, and a zoom out with a
    /// fractional translation.
    fn multiapp_views() -> Vec<(&'static str, View)> {
        let mut zoom = View::new(1.0, 0.0, [0.0, 0.0]).unwrap();
        assert!(zoom.zoom_about(1.7, [413.3, 287.9]));
        let mut panned = zoom;
        assert!(panned.pan_whole([-37, 21]));
        let mut out = View::new(1.0, 0.0, [0.0, 0.0]).unwrap();
        assert!(out.zoom_about(0.8, [640.0, 400.0]));
        out.frac = [0.31, -0.42];
        vec![
            ("zoom 1.7", zoom),
            ("zoom 1.7 panned", panned),
            ("zoom 0.8 fractional", out),
        ]
    }

    /// Each multi-app scene zoomed: `simd` equal to `cpu` byte for byte.
    #[test]
    fn simd_multiapp_zoomed_equal_cpu() {
        for (name, kind) in [
            ("glyph", MultiAppKind::Glyph),
            ("line", MultiAppKind::Line),
            ("paragraph", MultiAppKind::Paragraph),
        ] {
            let scene = multiapp_scene(name, kind, MULTI).unwrap();
            let mut cpu = Stage::new(RendererKind::Cpu).unwrap();
            let mut simd = Stage::new(RendererKind::Simd).unwrap();
            for (what, v) in multiapp_views() {
                let (want, _) = staged(&mut cpu, &scene, &v, MULTI);
                let (got, _) = staged(&mut simd, &scene, &v, MULTI);
                assert!(got == want, "{name} {what}: simd differs from cpu");
            }
        }
    }

    /// The sheared snippet views and the zoomed Glyph scene on `metal`
    /// (render in place, T8), equal to `cpu` byte for byte; GPU, only with
    /// `SPINEXT_REQUIRE_METAL=1` (otherwise a skip line and a pass).
    #[test]
    fn gpu_sheared_and_multiapp_frames_equal_cpu() {
        if std::env::var_os("SPINEXT_REQUIRE_METAL").is_none() {
            println!(
                "SKIPPED: gpu_sheared_and_multiapp_frames_equal_cpu: SPINEXT_REQUIRE_METAL is not set"
            );
            return;
        }
        let mut metal = Stage::new(RendererKind::Metal).expect("a Metal device");
        let mut cpu = Stage::new(RendererKind::Cpu).unwrap();
        let snippet = snippet();
        let glyph = multiapp_scene("glyph", MultiAppKind::Glyph, MULTI).unwrap();
        let cases: Vec<(&DemoScene, SurfaceSize, &'static str, View)> = sheared_views(&snippet)
            .into_iter()
            .map(|(n, v)| (&snippet, SIZE, n, v))
            .chain(
                multiapp_views()
                    .into_iter()
                    .map(|(n, v)| (&glyph, MULTI, n, v)),
            )
            .collect();
        let mut last: Option<&str> = None;
        for (scene, size, name, view) in cases {
            if last != Some(&scene.name) {
                cpu.clear().unwrap();
                metal.clear().unwrap();
                last = Some(&scene.name);
            }
            let (want, _) = staged(&mut cpu, scene, &view, size);
            let built = metal.build(scene, &view, size, scene.background).unwrap();
            let DemoRenderer::Metal(r) = metal.renderer() else {
                unreachable!()
            };
            let token = r
                .render_in_place(&built.frame, TileSize::T8, &built.frame.damage)
                .unwrap();
            let pixels = token.pixels();
            drop(token);
            metal.release(&built.stale).unwrap();
            if pixels != want {
                let n = pixels
                    .chunks(4)
                    .zip(want.chunks(4))
                    .filter(|(a, b)| a != b)
                    .count();
                panic!(
                    "{} {name}: metal differs from cpu at {n} pixels",
                    scene.name
                );
            }
        }
    }
}
