// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Step rl2-t (design/015, "Testing plan"): the frame builder as it stood
//! before step rl3, frozen as test-only code ([`oracle`]), and the
//! equality tests that drive the live builder ([`build_frame`],
//! [`build_frame_guarded`], [`Stage`]) and the oracle in lockstep: two
//! caches and two renderers of one kind, the same views, and after every
//! frame the two `Built`s equal field by field (`stale` in order), the
//! same ids released in the same order, the same cache length, the same
//! bytes, and on `metal` the same frame, flush and pool logs. The three
//! renderers' test (R46) runs one sequence on `cpu`, `simd` and `metal`.
//! The gap 2 test drives `spinext_retain::Layer` directly on `metal`; it
//! is ignored until tl4.
//!
//! Only the live code's public surface is used, so that rl3 may change
//! anything private. The oracle calls the live code's pure helpers that
//! design/015's "Migration" leaves alone: the clipper
//! ([`super::clip`]), the view arithmetic and the guard rectangle
//! ([`super::view`]), [`window_clip`], [`DemoRenderer`] and the scene
//! loaders. Everything else of the cache and the two passes is copied.
//!
//! Mutations of the live `demo/frame.rs`, run and restored (D-19): the
//! stale list reversed, and a requested key also returned as stale, each
//! caught by `oracle_scripted_views_snippet`, `oracle_scripted_views_large`
//! and `oracle_seeded_mixes` (the stale lists differ); the fresh fills
//! rasterized in reverse order, ids reversed back so that the frames
//! still draw right: caught by the same three (the frames name other
//! ids); a hit prepared again (the frame's first key never found):
//! caught by `oracle_scripted_views_large` and `oracle_seeded_mixes`
//! (the frames differ), not by the snippet's scripted views, whose full
//! passes have no hit.

use spinext_core::{Color, Frame, RasterId, Renderer, SurfaceSize, Target, TileSize};
use spinext_metal::renderer::testing::{FlushLog, FrameLog, Hooks, PoolLog};

use super::frame::{
    Built, Clips, DemoRenderer, DemoScene, RasterCache, Stage, build_frame, build_frame_guarded,
    load_scene, multiapp_scene,
};
use super::scenes::{Home, MultiAppKind, TIGER, stroke_level};
use super::view::{RendererKind, View};
use crate::workloads::bench::{BenchKind, read_bench, scripted_views};

use oracle::OracleStage;

/// Today's frame builder, frozen: `RasterCache`, `build`, `shift`, `full`
/// and `Stage` of `demo/frame.rs` as they stood before rl3, renamed
/// where they meet the tests (`OracleCache`, `OracleStage`). The cache's
/// `full_only` switch is left out: the oracle always takes the fast path
/// as the live code does by default.
mod oracle {
    use std::collections::HashMap;
    use std::collections::hash_map::Entry;
    use std::fmt;
    use std::hash::{BuildHasherDefault, Hasher};

    use spinext_core::{
        Color, Fill, Frame, Group, GroupClip, Instance, PreparedFill, RasterId, Rect, Renderer,
        SurfaceSize, Transform,
    };
    use spinext_testkit::scene::{FillId, map_points};

    use crate::demo::clip::{self, OVERSIZED_PX, Region};
    use crate::demo::frame::{Built, Clips, DemoRenderer, DemoScene, window_clip};
    use crate::demo::view::{FrameKind, Guard, RendererKind, View, frame_kind, place};

    /// A raster's key: its fill, L and phase, bit for bit, and for a
    /// clipped fill its offset from G's origin.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    struct Key {
        fill: FillId,
        l: [u64; 4],
        phase: [u64; 2],
        clip: Option<[i64; 2]>,
    }

    /// The builder's hasher, copied: its output decides the maps'
    /// iteration order, and so the order of the stale list.
    #[derive(Clone, Copy, Debug, Default)]
    struct WordHasher(u64);

    impl WordHasher {
        #[inline]
        fn add(&mut self, w: u64) {
            self.0 = (self.0.rotate_left(5) ^ w).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
    }

    impl Hasher for WordHasher {
        #[inline]
        fn write(&mut self, bytes: &[u8]) {
            let (words, rest) = bytes.as_chunks::<8>();
            for w in words {
                self.add(u64::from_le_bytes(*w));
            }
            if !rest.is_empty() {
                let mut b = [0u8; 8];
                b[..rest.len()].copy_from_slice(rest);
                self.add(u64::from_le_bytes(b));
            }
        }

        #[inline]
        fn write_u8(&mut self, v: u8) {
            self.add(u64::from(v));
        }

        #[inline]
        fn write_u32(&mut self, v: u32) {
            self.add(u64::from(v));
        }

        #[inline]
        fn write_u64(&mut self, v: u64) {
            self.add(v);
        }

        #[inline]
        fn write_usize(&mut self, v: usize) {
            self.add(v as u64);
        }

        #[inline]
        fn finish(&self) -> u64 {
            self.0.rotate_left(26)
        }
    }

    type WordMap<K, V> = HashMap<K, V, BuildHasherDefault<WordHasher>>;

    #[derive(Clone, Copy, Debug)]
    struct Held {
        id: RasterId,
        shortened: usize,
    }

    #[derive(Debug, Default)]
    struct Boxes {
        l: [u64; 4],
        of: WordMap<FillId, Option<[f64; 4]>>,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct SceneMark {
        at: usize,
        instances: (usize, usize),
        groups: usize,
        fills: usize,
        level: i32,
        clips: Clips,
    }

    impl SceneMark {
        fn of(scene: &DemoScene) -> SceneMark {
            let f = &scene.desc.frame;
            SceneMark {
                at: std::ptr::from_ref(scene) as usize,
                instances: (f.instances.as_ptr() as usize, f.instances.len()),
                groups: f.groups.len(),
                fills: scene.desc.fills.len(),
                level: scene.level,
                clips: scene.clips,
            }
        }
    }

    #[derive(Debug)]
    struct Last {
        scene: SceneMark,
        view: View,
        size: SurfaceSize,
        guarded: bool,
        frame: Frame,
        sources: Vec<usize>,
        culled: usize,
        clipped: usize,
        shortened: usize,
    }

    /// The frozen `RasterCache`.
    #[derive(Debug, Default)]
    pub(super) struct OracleCache {
        rasters: WordMap<Key, Held>,
        guard: Option<Guard>,
        boxes: Boxes,
        last: Option<Last>,
        /// Whether the last frame built was a move's shift.
        pub(super) shifted: bool,
    }

    impl OracleCache {
        pub(super) fn len(&self) -> usize {
            self.rasters.len()
        }

        pub(super) fn take_all(&mut self) -> Vec<RasterId> {
            self.guard = None;
            self.boxes = Boxes::default();
            self.last = None;
            self.rasters.drain().map(|(_, h)| h.id).collect()
        }
    }

    #[derive(Clone, Copy, Debug)]
    enum Who {
        Instance(usize),
        Group(usize),
    }

    impl fmt::Display for Who {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            match self {
                Who::Instance(n) => write!(f, "instance {n}"),
                Who::Group(n) => write!(f, "group {n}"),
            }
        }
    }

    fn offset_i32(d: [i64; 2], what: Who) -> Result<(i32, i32), String> {
        match (i32::try_from(d[0]), i32::try_from(d[1])) {
            (Ok(x), Ok(y)) => Ok((x, y)),
            _ => Err(format!("{what}: offset {d:?} out of range")),
        }
    }

    /// The frozen `build_frame` (`guarded` false) and
    /// `build_frame_guarded` (`guarded` true).
    pub(super) fn build_frame<R: Renderer + ?Sized>(
        scene: &DemoScene,
        view: &View,
        size: SurfaceSize,
        background: Color,
        renderer: &mut R,
        cache: &mut OracleCache,
        guarded: bool,
    ) -> Result<Built, String> {
        build(scene, view, size, background, renderer, cache, guarded)
    }

    #[derive(Clone, Copy, Debug)]
    enum Source {
        Cached(Held),
        Fresh(usize),
    }

    type Placed = Option<(usize, (i32, i32))>;

    fn build<R: Renderer + ?Sized>(
        scene: &DemoScene,
        view: &View,
        size: SurfaceSize,
        background: Color,
        renderer: &mut R,
        cache: &mut OracleCache,
        guarded: bool,
    ) -> Result<Built, String> {
        if let Some(b) = shift(scene, view, size, background, cache, guarded) {
            cache.shifted = true;
            return Ok(b);
        }
        cache.shifted = false;
        cache.last = None;
        let built = full(scene, view, size, background, renderer, cache, guarded)?;
        let sources = match scene.clips {
            Clips::Surface => Vec::new(),
            Clips::Windows => built.1,
        };
        cache.last = Some(Last {
            scene: SceneMark::of(scene),
            view: *view,
            size,
            guarded,
            frame: built.0.frame.clone(),
            sources,
            culled: built.0.culled,
            clipped: built.0.clipped,
            shortened: built.0.shortened,
        });
        Ok(built.0)
    }

    fn shift(
        scene: &DemoScene,
        view: &View,
        size: SurfaceSize,
        background: Color,
        cache: &mut OracleCache,
        guarded: bool,
    ) -> Option<Built> {
        let last = cache.last.as_mut()?;
        if last.guarded != guarded
            || last.size != size
            || last.scene != SceneMark::of(scene)
            || frame_kind(Some(&last.view), view) != FrameKind::Move
        {
            return None;
        }
        if guarded && !cache.guard?.holds(view, (size.width, size.height)) {
            return None;
        }
        let pan = |a: usize| -> Option<i32> {
            i32::try_from(view.whole[a].checked_sub(last.view.whole[a])?).ok()
        };
        let (px, py) = (pan(0)?, pan(1)?);
        let moved = (|| -> Option<()> {
            let frame = &mut last.frame;
            for (i, inst) in frame.instances.iter_mut().enumerate() {
                inst.dx = inst.dx.checked_add(px)?;
                inst.dy = inst.dy.checked_add(py)?;
                if scene.clips == Clips::Windows {
                    let n = *last.sources.get(i)?;
                    inst.clip = window_clip(view, scene.desc.frame.instances.get(n)?.clip, size)?;
                }
            }
            for g in &mut frame.groups {
                if let Some(c) = &mut g.clip {
                    c.dx = c.dx.checked_add(px)?;
                    c.dy = c.dy.checked_add(py)?;
                }
            }
            frame.background = background;
            Some(())
        })();
        if moved.is_none() {
            cache.last = None;
            return None;
        }
        last.view = *view;
        Some(Built {
            frame: last.frame.clone(),
            prepared: 0,
            segments: 0,
            stale: Vec::new(),
            culled: last.culled,
            clipped: last.clipped,
            shortened: last.shortened,
            reguarded: false,
        })
    }

    fn full<R: Renderer + ?Sized>(
        scene: &DemoScene,
        view: &View,
        size: SurfaceSize,
        background: Color,
        renderer: &mut R,
        cache: &mut OracleCache,
        guarded: bool,
    ) -> Result<(Built, Vec<usize>), String> {
        let m = view.matrix();
        let l = [m[0][0], m[0][1], m[1][0], m[1][1]].map(f64::to_bits);
        let dims = (size.width, size.height);
        let (guard, reguarded) = match cache.guard {
            Some(g) if guarded && g.holds(view, dims) => (Some(g), false),
            _ if guarded => (Some(Guard::around(view, dims)), true),
            _ => (None, false),
        };
        let region = match guard {
            Some(g) => Some((
                g.rect(view).ok_or("the guard rectangle does not apply")?,
                g.origin(view).ok_or("the guard rectangle does not apply")?,
            )),
            None => None,
        };
        let mut wanted: Vec<(Key, Source)> = Vec::new();
        let mut index: WordMap<Key, usize> = WordMap::default();
        let mut fresh: Vec<PreparedFill> = Vec::new();
        let mut fresh_shortened: Vec<usize> = Vec::new();
        let mut boxes: WordMap<FillId, Option<[f64; 4]>> = WordMap::default();
        let same_l = cache.boxes.l == l;
        let mut culled = 0;
        let mut placed =
            |fill: FillId, dx: i32, dy: i32, cull: bool, what: Who| -> Result<Placed, String> {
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
                let mut clip_at: Option<[i64; 4]> = None;
                let mut origin = [0i64; 2];
                if let Some((g, o)) = region {
                    let b = match same_l.then(|| cache.boxes.of.get(&fill)).flatten() {
                        Some(b) => *b,
                        None => *boxes
                            .entry(fill)
                            .or_insert_with(|| clip::transformed_box(&f.path, m)),
                    };
                    let Some(b) = b else {
                        return Ok(None);
                    };
                    if b.iter().any(|v| v.is_nan()) {
                        return Err(format!("{what}: {fill} has a point that is not finite"));
                    }
                    let c = [
                        p.offset[0] as f64 + p.phase[0],
                        p.offset[1] as f64 + p.phase[1],
                    ];
                    let misses = c[0] + b[2] < g[0] as f64
                        || c[0] + b[0] > g[2] as f64
                        || c[1] + b[3] < g[1] as f64
                        || c[1] + b[1] > g[3] as f64;
                    if cull && misses {
                        return Ok(None);
                    }
                    if b.iter().any(|v| v.abs() > OVERSIZED_PX) {
                        clip_at = Some(g);
                        origin = o;
                    }
                }
                let key = Key {
                    fill,
                    l,
                    phase: p.phase.map(f64::to_bits),
                    clip: clip_at.map(|_| [p.offset[0] - origin[0], p.offset[1] - origin[1]]),
                };
                let k = match index.entry(key) {
                    Entry::Occupied(e) => *e.get(),
                    Entry::Vacant(e) => {
                        let source = match cache.rasters.get(&key) {
                            Some(h) => Source::Cached(*h),
                            None => {
                                let s = view.inverse_linear(p.phase);
                                match clip_at {
                                    Some(g) => {
                                        let c = clip::clip_fill(
                                            &f.path,
                                            f.rule,
                                            m,
                                            s,
                                            &Region {
                                                guard: g,
                                                origin,
                                                offset: p.offset,
                                            },
                                        )
                                        .map_err(|e| format!("{what}: clipping {fill}: {e}"))?;
                                        fresh.push(c.fill);
                                        fresh_shortened.push(c.shortened);
                                    }
                                    None => {
                                        let path = map_points(&f.path, |q| {
                                            spinext_core::Point::new(q.x + s[0], q.y + s[1])
                                        });
                                        let fill = Fill {
                                            path,
                                            rule: f.rule,
                                            transform: Transform::new(
                                                m[0][0], m[0][1], m[1][0], m[1][1],
                                            ),
                                        };
                                        fresh.push(
                                            spinext_core::prepare(&fill)
                                                .map_err(|e| format!("{what}: {e:?}"))?,
                                        );
                                        fresh_shortened.push(0);
                                    }
                                }
                                Source::Fresh(fresh.len() - 1)
                            }
                        };
                        e.insert(wanted.len());
                        wanted.push((key, source));
                        wanted.len() - 1
                    }
                };
                let offset = if clip_at.is_some() { origin } else { p.offset };
                Ok(Some((k, offset_i32(offset, what)?)))
            };
        let surface = Rect::of_surface(size);
        let mut instances = Vec::with_capacity(scene.desc.frame.instances.len());
        let mut sources = Vec::new();
        for (n, inst) in scene.desc.frame.instances.iter().enumerate() {
            let Some((k, (dx, dy))) = placed(inst.fill, inst.dx, inst.dy, true, Who::Instance(n))?
            else {
                culled += 1;
                continue;
            };
            let clip = match scene.clips {
                Clips::Surface => surface,
                Clips::Windows => {
                    sources.push(n);
                    window_clip(view, inst.clip, size).ok_or_else(|| {
                        format!(
                            "instance {n}: a multi-app scene takes pans and zoom only, not \
                             rotation or shear"
                        )
                    })?
                }
            };
            instances.push((k, inst, dx, dy, clip));
        }
        let mut groups = Vec::with_capacity(scene.desc.frame.groups.len());
        for (n, g) in scene.desc.frame.groups.iter().enumerate() {
            let clip = match g.clip {
                Some(c) => {
                    let fill = FillId(c.raster.0);
                    let what = Who::Group(n + 1);
                    match placed(fill, c.dx, c.dy, false, what)? {
                        Some(p) => Some(p),
                        None => return Err(format!("{what}: its clip {fill} has no points")),
                    }
                }
                None => None,
            };
            groups.push((g, clip));
        }
        let prepared = fresh.len();
        let segments = fresh.iter().map(|f| f.segments.len()).sum();
        let ids = renderer
            .rasterize_all(&fresh)
            .map_err(|e| format!("rasterize: {e:?}"))?;
        let fresh_held: Vec<Held> = ids
            .into_iter()
            .zip(fresh_shortened)
            .map(|(id, shortened)| Held { id, shortened })
            .collect();
        let mut kept: WordMap<Key, Held> =
            WordMap::with_capacity_and_hasher(wanted.len(), Default::default());
        let mut raster: Vec<RasterId> = Vec::with_capacity(wanted.len());
        let (mut clipped, mut shortened) = (0, 0);
        for (key, source) in &wanted {
            let held = match *source {
                Source::Cached(h) => h,
                Source::Fresh(i) => fresh_held[i],
            };
            if key.clip.is_some() {
                clipped += 1;
                shortened += held.shortened;
            }
            kept.insert(*key, held);
            raster.push(held.id);
        }
        let stale = std::mem::replace(&mut cache.rasters, kept)
            .into_iter()
            .filter(|(k, _)| !cache.rasters.contains_key(k))
            .map(|(_, h)| h.id)
            .collect();
        if guarded {
            cache.guard = guard;
            if same_l {
                cache.boxes.of.extend(boxes);
            } else {
                cache.boxes = Boxes { l, of: boxes };
            }
        }
        let frame = Frame {
            size,
            background,
            instances: instances
                .into_iter()
                .map(|(k, inst, dx, dy, clip)| Instance {
                    raster: raster[k],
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
                        raster: raster[k],
                        dx,
                        dy,
                    }),
                })
                .collect(),
            damage: vec![surface],
            paints: Vec::new(),
        };
        Ok((
            Built {
                frame,
                prepared,
                segments,
                stale,
                culled,
                clipped,
                shortened,
                reguarded,
            },
            sources,
        ))
    }

    /// The frozen `Stage`: one renderer and its cache; a switch drops
    /// both, a clear releases every raster the cache holds.
    pub(super) struct OracleStage {
        pub(super) renderer: DemoRenderer,
        pub(super) cache: OracleCache,
    }

    impl OracleStage {
        pub(super) fn new(kind: RendererKind) -> OracleStage {
            OracleStage {
                renderer: DemoRenderer::new(kind).expect("the oracle's renderer"),
                cache: OracleCache::default(),
            }
        }

        pub(super) fn switch(&mut self, kind: RendererKind) {
            let next = DemoRenderer::new(kind).expect("the oracle's renderer");
            self.renderer = next;
            self.cache = OracleCache::default();
        }

        /// Empties the cache and releases its rasters; the ids, in the
        /// order released, and the first release error.
        pub(super) fn clear(&mut self) -> (Vec<RasterId>, Result<(), String>) {
            let ids = self.cache.take_all();
            let r = self.release(&ids);
            (ids, r)
        }

        pub(super) fn release(&mut self, ids: &[RasterId]) -> Result<(), String> {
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

        pub(super) fn build(
            &mut self,
            scene: &DemoScene,
            view: &View,
            size: SurfaceSize,
            background: Color,
            guarded: bool,
        ) -> Result<Built, String> {
            build_frame(
                scene,
                view,
                size,
                background,
                self.renderer.renderer(),
                &mut self.cache,
                guarded,
            )
        }
    }
}

/// The snippet scene of `frame.rs`'s tests, copied (its test module is
/// private): fills, a stroke with a fill on one path, an opacity group,
/// an arc.
const SNIPPET: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 80">
  <rect x="5" y="5" width="40" height="30" fill="#c03020"/>
  <path d="M 50 10 C 90 0 95 40 60 45 Z" fill="#2050c0" stroke="#000" stroke-width="2"/>
  <g opacity="0.6">
    <circle cx="30" cy="55" r="18" fill="#20a040"/>
    <path d="M 10 70 L 90 60" stroke="#804000" stroke-width="3" stroke-linecap="round"/>
  </g>
  <path d="M 60 70 A 15 8 30 1 1 85 72" fill="none" stroke="#6000a0" stroke-width="1.5"/>
</svg>"##;

/// A scene with group clips, nested, and a fill larger than the view,
/// so that group clips are placed and moved and deep zooms clip.
const CLIPPED: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 80">
  <clipPath id="c"><circle cx="40" cy="40" r="25"/></clipPath>
  <clipPath id="d"><rect x="30" y="20" width="50" height="30"/></clipPath>
  <rect x="-300" y="-300" width="700" height="700" fill="#e0e0f0"/>
  <g clip-path="url(#c)">
    <rect x="10" y="10" width="60" height="60" fill="#c03020"/>
    <g clip-path="url(#d)" opacity="0.7">
      <rect x="20" y="15" width="70" height="50" fill="#2050c0"/>
    </g>
  </g>
  <path d="M 60 70 A 15 8 30 1 1 85 72" fill="none" stroke="#6000a0" stroke-width="1.5"/>
</svg>"##;

const SMALL: SurfaceSize = SurfaceSize::new(320, 200);
const LARGE: SurfaceSize = SurfaceSize::new(1280, 800);

/// A scene, its surface and its home view.
struct Case {
    scene: DemoScene,
    size: SurfaceSize,
    home: View,
}

impl Case {
    fn new(scene: DemoScene, size: SurfaceSize) -> Case {
        let home = View::home(scene.home, (size.width, size.height)).unwrap();
        Case { scene, size, home }
    }

    fn dims(&self) -> (u32, u32) {
        (self.size.width, self.size.height)
    }
}

fn snippet() -> Case {
    Case::new(
        load_scene("snippet", SNIPPET, Home::SceneSize, 1).unwrap(),
        SMALL,
    )
}

fn clipped() -> Case {
    Case::new(
        load_scene("clipped", CLIPPED, Home::SceneSize, 0).unwrap(),
        SMALL,
    )
}

fn glyph() -> Case {
    Case::new(
        multiapp_scene("glyph", MultiAppKind::Glyph, LARGE).unwrap(),
        LARGE,
    )
}

/// Tiger at 1280 × 800 as the bench loads it (`bench_blocks.rs`
/// `bench_scene`), its file found where the demo and `frame.rs`'s tests
/// look (the workspace's `target/bench-scenes/`; `SPINEXT_BENCH_SCENES`
/// is not read, as those tests do not read it), checked, loaded at the
/// home view's stroke level. `None`, with a skip line naming `test`,
/// when the file is missing or differs.
fn tiger(test: &str) -> Option<Case> {
    let bytes = match read_bench(&TIGER, None) {
        Ok((b, _)) => b,
        Err(e) => {
            println!("SKIPPED (Tiger part): {test}: {e}");
            return None;
        }
    };
    let text = String::from_utf8(bytes).unwrap();
    let first = load_scene(TIGER.name, &text, TIGER.home, 0).unwrap();
    let home = View::home(first.home, (LARGE.width, LARGE.height)).unwrap();
    let scene = match stroke_level(home.scale) {
        level if level != 0 && TIGER.strokes => {
            load_scene(TIGER.name, &text, TIGER.home, level).unwrap()
        }
        _ => first,
    };
    Some(Case::new(scene, LARGE))
}

fn metal_required(test: &str) -> bool {
    if std::env::var_os("SPINEXT_REQUIRE_METAL").is_none() {
        println!("SKIPPED: {test}: SPINEXT_REQUIRE_METAL is not set");
        return false;
    }
    true
}

/// One step of a script: a frame of case `case` under `view`, a clear
/// (the scene's rasters released), or a renderer switch.
#[derive(Clone, Copy, Debug)]
enum Step {
    Frame(usize, View),
    Clear,
    Switch(RendererKind),
}

/// The live side: the demo's [`Stage`] (guarded frames, its own `switch`
/// and `clear`), or a bare renderer and [`RasterCache`] driven through
/// [`build_frame`] or [`build_frame_guarded`].
#[allow(clippy::large_enum_variant)]
enum Live {
    Staged(Stage),
    Bare(DemoRenderer, RasterCache),
}

/// What a frame did, for the three renderers' comparison.
struct Outcome {
    built: Result<Built, String>,
    held: usize,
    bytes: Vec<u8>,
}

/// The live builder and the oracle, each with its own renderer of one
/// kind and its own cache, driven in lockstep.
struct Lockstep {
    name: String,
    live: Live,
    oracle: OracleStage,
    guarded: bool,
    tile: TileSize,
    frames: usize,
    seen: Seen,
}

/// What the frames of a run exercised, counted on the oracle's side.
#[derive(Clone, Copy, Debug, Default)]
struct Seen {
    /// Moves the oracle shifted.
    shifted: usize,
    /// Frames with both hits and misses.
    partial: usize,
    /// Frames with a stale raster.
    stale: usize,
    /// Frames with a clipped raster.
    clipped: usize,
    /// Frames that made G again.
    reguarded: usize,
    /// Frames with an instance culled.
    culled: usize,
    /// Error frames.
    errors: usize,
}

impl Seen {
    fn add(&mut self, o: Seen) {
        self.shifted += o.shifted;
        self.partial += o.partial;
        self.stale += o.stale;
        self.clipped += o.clipped;
        self.reguarded += o.reguarded;
        self.culled += o.culled;
        self.errors += o.errors;
    }
}

impl Lockstep {
    /// Through [`Stage`] when `staged` (guarded frames), else bare.
    fn new(name: &str, kind: RendererKind, staged: bool, guarded: bool) -> Lockstep {
        assert!(guarded || !staged, "a stage builds guarded frames");
        let live = if staged {
            Live::Staged(Stage::new(kind).unwrap())
        } else {
            Live::Bare(DemoRenderer::new(kind).unwrap(), RasterCache::new())
        };
        Lockstep {
            name: format!("{name} on {kind:?}"),
            live,
            oracle: OracleStage::new(kind),
            guarded,
            tile: TileSize::T16,
            frames: 0,
            seen: Seen::default(),
        }
    }

    fn live_renderer(&mut self) -> &mut DemoRenderer {
        match &mut self.live {
            Live::Staged(s) => s.renderer(),
            Live::Bare(r, _) => r,
        }
    }

    fn live_len(&self) -> usize {
        match &self.live {
            Live::Staged(s) => s.cache().len(),
            Live::Bare(_, c) => c.len(),
        }
    }

    fn live_release(&mut self, ids: &[RasterId]) -> Result<(), String> {
        match &mut self.live {
            Live::Staged(s) => s.release(ids),
            Live::Bare(r, _) => {
                let r = r.renderer();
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
        }
    }

    /// On `metal`, the two renderers' logs are equal.
    fn same_logs(&mut self, what: &str) {
        let a = logs(self.live_renderer());
        let b = logs(&mut self.oracle.renderer);
        assert_eq!(a, b, "{what}: the metal logs differ");
    }

    fn step(&mut self, cases: &[Case], step: Step) -> Option<Outcome> {
        match step {
            Step::Frame(c, view) => {
                let case = &cases[c];
                Some(self.frame(&case.scene, &view, case.size))
            }
            Step::Clear => {
                self.clear();
                None
            }
            Step::Switch(kind) => {
                self.switch(kind);
                None
            }
        }
    }

    /// One frame on both sides: built, compared, drawn, compared,
    /// stale rasters released, compared.
    fn frame(&mut self, scene: &DemoScene, view: &View, size: SurfaceSize) -> Outcome {
        let what = format!(
            "{} frame {} ({} {view:?})",
            self.name, self.frames, scene.name
        );
        self.frames += 1;
        let guarded = self.guarded;
        let live = match &mut self.live {
            Live::Staged(s) => s.build(scene, view, size, scene.background),
            Live::Bare(r, c) if guarded => {
                build_frame_guarded(scene, view, size, scene.background, r.renderer(), c)
            }
            Live::Bare(r, c) => build_frame(scene, view, size, scene.background, r.renderer(), c),
        };
        let oracle = self
            .oracle
            .build(scene, view, size, scene.background, guarded);
        let held = self.live_len();
        assert_eq!(held, self.oracle.cache.len(), "{what}: the caches' lengths");
        let (live, oracle) = match (live, oracle) {
            (Ok(a), Ok(b)) => (a, b),
            (Err(a), Err(b)) => {
                assert_eq!(a, b, "{what}: the errors differ");
                self.seen.errors += 1;
                self.same_logs(&what);
                return Outcome {
                    built: Err(a),
                    held,
                    bytes: Vec::new(),
                };
            }
            (a, b) => panic!("{what}: live {a:?}, oracle {b:?}"),
        };
        same_built(&live, &oracle, &what);
        let seen = &mut self.seen;
        seen.shifted += usize::from(self.oracle.cache.shifted);
        seen.partial += usize::from(oracle.prepared > 0 && oracle.prepared < held);
        seen.stale += usize::from(!oracle.stale.is_empty());
        seen.clipped += usize::from(oracle.clipped > 0);
        seen.reguarded += usize::from(oracle.reguarded);
        seen.culled += usize::from(oracle.culled > 0);
        let tile = self.tile;
        let a = draw(self.live_renderer(), &live.frame, tile);
        let b = draw(&mut self.oracle.renderer, &oracle.frame, tile);
        assert!(a == b, "{what}: the bytes differ");
        self.same_logs(&what);
        let ra = self.live_release(&live.stale);
        let rb = self.oracle.release(&oracle.stale);
        assert_eq!(ra, rb, "{what}: the releases' results");
        ra.unwrap_or_else(|e| panic!("{what}: {e}"));
        self.same_logs(&format!("{what}, after the releases"));
        Outcome {
            built: Ok(live),
            held,
            bytes: a,
        }
    }

    /// The scene's rasters released on both sides; bare, the ids in the
    /// order released are compared.
    fn clear(&mut self) {
        let what = format!("{} clear after frame {}", self.name, self.frames);
        let (ids, rb) = self.oracle.clear();
        let ra = match &mut self.live {
            Live::Staged(s) => s.clear(),
            Live::Bare(_, c) => {
                let live_ids = c.take_all();
                assert_eq!(live_ids, ids, "{what}: the ids released");
                self.live_release(&live_ids)
            }
        };
        assert_eq!(ra, rb, "{what}");
        ra.unwrap();
        assert_eq!(self.live_len(), 0, "{what}");
        assert_eq!(self.oracle.cache.len(), 0, "{what}");
        self.same_logs(&what);
    }

    fn switch(&mut self, kind: RendererKind) {
        match &mut self.live {
            Live::Staged(s) => s.switch(kind).unwrap(),
            Live::Bare(r, c) => {
                *r = DemoRenderer::new(kind).unwrap();
                *c = RasterCache::new();
            }
        }
        self.oracle.switch(kind);
        assert_eq!(self.live_len(), 0);
        assert_eq!(self.oracle.cache.len(), 0);
    }
}

/// Two `Built`s equal field by field, `stale` in order.
fn same_built(a: &Built, b: &Built, what: &str) {
    assert!(a.frame == b.frame, "{what}: the frames differ");
    assert_eq!(a.prepared, b.prepared, "{what}: prepared");
    assert_eq!(a.segments, b.segments, "{what}: segments");
    assert_eq!(a.stale, b.stale, "{what}: stale");
    assert_eq!(a.culled, b.culled, "{what}: culled");
    assert_eq!(a.clipped, b.clipped, "{what}: clipped");
    assert_eq!(a.shortened, b.shortened, "{what}: shortened");
    assert_eq!(a.reguarded, b.reguarded, "{what}: reguarded");
}

/// `frame` drawn: `cpu` and `simd` into a target, `metal` in place (then
/// read back, which waits).
fn draw(r: &mut DemoRenderer, frame: &Frame, tile: TileSize) -> Vec<u8> {
    match r {
        DemoRenderer::Metal(m) => {
            let token = m.render_in_place(frame, tile, &frame.damage).unwrap();
            token.pixels()
        }
        _ => {
            let mut target = Target::new(frame.size);
            r.renderer().render(frame, tile, &mut target).unwrap();
            target.into_bytes()
        }
    }
}

/// `metal`'s frame, flush and pool logs; `None` on the others.
fn logs(r: &mut DemoRenderer) -> Option<(FrameLog, FlushLog, PoolLog)> {
    match r {
        DemoRenderer::Metal(m) => Some((m.frame_log(), m.flush_log(), m.pool_log())),
        _ => None,
    }
}

/// Every bench kind's scripted views from `case`'s home, alternated as a
/// bench block alternates them, `frames` frames each, the cache cleared
/// before each kind; a kind whose views do not exist (past a clamp) is
/// left out with a line.
fn scripted(c: usize, case: &Case, frames: usize) -> Vec<Step> {
    let mut steps = Vec::new();
    for kind in BenchKind::ALL {
        let Some(views) = scripted_views(kind, case.home, case.dims()) else {
            println!("{}: no {} views", case.scene.name, kind.name());
            continue;
        };
        steps.push(Step::Clear);
        for i in 0..frames {
            steps.push(Step::Frame(c, views[i % 2]));
        }
    }
    steps
}

/// SplitMix64: the seeded mixes' generator.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    /// Uniform in [lo, hi).
    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * ((self.next() >> 11) as f64 / (1u64 << 53) as f64)
    }

    fn int(&mut self, lo: i64, hi: i64) -> i64 {
        lo + self.below((hi - lo + 1) as u64) as i64
    }
}

/// A seeded mix of `frames` frames over `cases` (the cases of one
/// surface size, the cache cleared at each change of case, as the demo
/// clears at a scene change): whole-pixel moves (some far enough to
/// make G again), zooms, rotations, shears, fractional pans, the same
/// view again, home, a deep zoom, scene clears and, when `kinds` is not
/// empty, renderer switches to one of them. A multi-app scene's
/// rotations and shears are error frames, the view kept.
fn mix(seed: u64, cases: &[(usize, &Case)], frames: usize, kinds: &[RendererKind]) -> Vec<Step> {
    let mut rng = Rng(seed);
    let mut steps = Vec::new();
    let (mut c, mut case) = cases[0];
    let mut v = case.home;
    let mut n = 0;
    steps.push(Step::Frame(c, v));
    while n < frames {
        let (w, h) = (f64::from(case.size.width), f64::from(case.size.height));
        let at = [rng.range(0.0, w), rng.range(0.0, h)];
        let windows = case.scene.clips == Clips::Windows;
        let mut frame = v;
        match rng.below(100) {
            0..30 => {
                let far = rng.below(5) == 0;
                let r = if far { 400 } else { 40 };
                v.pan_whole([rng.int(-r, r), rng.int(-r, r)]);
                frame = v;
            }
            30..42 => {
                v.zoom_about(rng.range(0.6, 1.7), at);
                frame = v;
            }
            42..52 => {
                if windows {
                    frame.rotate_about(rng.range(-0.6, 0.6), at);
                } else {
                    v.rotate_about(rng.range(-0.6, 0.6), at);
                    frame = v;
                }
            }
            52..56 => {
                if windows {
                    frame.shear_about(rng.range(-0.2, 0.2), at);
                } else {
                    v.shear_about(rng.range(-0.2, 0.2), at);
                    frame = v;
                }
            }
            56..68 => {
                v.pan_by([rng.range(-3.0, 3.0), rng.range(-3.0, 3.0)]);
                frame = v;
            }
            68..74 => {}
            74..79 => {
                v = case.home;
                frame = v;
            }
            79..84 => {
                v = case.home;
                v.zoom_about([60.0, 240.0, 1000.0][rng.below(3) as usize], at);
                frame = v;
            }
            84..90 => steps.push(Step::Clear),
            90..95 if !kinds.is_empty() => {
                steps.push(Step::Switch(kinds[rng.below(kinds.len() as u64) as usize]));
            }
            _ if cases.len() > 1 => {
                (c, case) = cases[rng.below(cases.len() as u64) as usize];
                steps.push(Step::Clear);
                v = case.home;
                frame = v;
            }
            _ => {}
        }
        steps.push(Step::Frame(c, frame));
        n += 1;
    }
    steps
}

/// Runs `steps` on every side; with more than one side (one per
/// renderer, R46), each frame's hits, misses, stale list, frame and
/// bytes equal the first side's.
fn run(sides: &mut [Lockstep], cases: &[Case], steps: &[Step]) {
    for (i, step) in steps.iter().enumerate() {
        let outs: Vec<Option<Outcome>> = sides.iter_mut().map(|s| s.step(cases, *step)).collect();
        let Some(Some(first)) = outs.first() else {
            continue;
        };
        for (s, out) in sides.iter().zip(&outs).skip(1) {
            let out = out.as_ref().unwrap();
            let what = format!("step {i}: {} against {}", s.name, sides[0].name);
            match (&first.built, &out.built) {
                (Ok(a), Ok(b)) => {
                    let decisions = |b: &Built, held: usize| (held - b.prepared, b.prepared);
                    assert_eq!(
                        decisions(a, first.held),
                        decisions(b, out.held),
                        "{what}: hits and misses"
                    );
                    assert_eq!(a.stale, b.stale, "{what}: stale");
                    assert!(a.frame == b.frame, "{what}: the frames differ");
                    if out.bytes != first.bytes {
                        let n = out
                            .bytes
                            .chunks(4)
                            .zip(first.bytes.chunks(4))
                            .filter(|(a, b)| a != b)
                            .count();
                        panic!("{what}: the bytes differ at {n} pixels");
                    }
                }
                (Err(a), Err(b)) => assert_eq!(a, b, "{what}"),
                (a, b) => panic!(
                    "{what}: {:?} against {:?}",
                    a.as_ref().err(),
                    b.as_ref().err()
                ),
            }
        }
    }
}

/// The scripted views and seeded mixes on `kind` (cases: the snippet and
/// the clipped scene, Glyph, Tiger when present); the mixes switch among
/// `switches`.
fn lockstep_all(test: &str, kind: RendererKind, switches: &[RendererKind], seeds: u64) {
    let small = [snippet(), clipped()];
    // Scripted views: unguarded and guarded bare, and through a stage.
    for (staged, guarded) in [(false, false), (false, true), (true, true)] {
        let mut s = Lockstep::new(
            &format!("scripted small staged={staged} guarded={guarded}"),
            kind,
            staged,
            guarded,
        );
        for (c, case) in small.iter().enumerate() {
            run(std::slice::from_mut(&mut s), &small, &scripted(c, case, 6));
        }
    }
    let large: Vec<Case> = std::iter::once(glyph()).chain(tiger(test)).collect();
    let mut s = Lockstep::new("scripted large", kind, true, true);
    for (c, case) in large.iter().enumerate() {
        run(std::slice::from_mut(&mut s), &large, &scripted(c, case, 6));
    }
    // Seeded mixes.
    let pairs: Vec<(usize, &Case)> = small.iter().enumerate().collect();
    for seed in 0..seeds {
        for (staged, guarded) in [(false, false), (false, true), (true, true)] {
            let mut s = Lockstep::new(
                &format!("mix {seed} small staged={staged} guarded={guarded}"),
                kind,
                staged,
                guarded,
            );
            run(
                std::slice::from_mut(&mut s),
                &small,
                &mix(seed, &pairs, 60, switches),
            );
        }
    }
    for (c, case) in large.iter().enumerate() {
        for seed in 0..2 {
            let mut s = Lockstep::new(&format!("mix {seed} {}", case.scene.name), kind, true, true);
            run(
                std::slice::from_mut(&mut s),
                &large,
                &mix(100 + seed, &[(c, case)], 30, switches),
            );
        }
    }
}

/// The scripted views of every bench kind on the snippet and the clipped
/// scene, unguarded and guarded, bare and through a [`Stage`], on `cpu`:
/// the live builder equals the oracle after every frame.
#[test]
fn oracle_scripted_views_snippet() {
    let small = [snippet(), clipped()];
    for (staged, guarded) in [(false, false), (false, true), (true, true)] {
        let mut s = Lockstep::new(
            &format!("scripted staged={staged} guarded={guarded}"),
            RendererKind::Cpu,
            staged,
            guarded,
        );
        for (c, case) in small.iter().enumerate() {
            run(std::slice::from_mut(&mut s), &small, &scripted(c, case, 6));
        }
        assert!(s.frames >= 60, "{} frames", s.frames);
        println!("scripted staged={staged} guarded={guarded}: {:?}", s.seen);
        assert!(s.seen.stale > 0 && (s.seen.shifted > 0 || !guarded || !staged));
    }
}

/// The scripted views of every bench kind on Glyph (whose rotations are
/// error frames) and Tiger when present, through a [`Stage`] on `cpu`.
#[test]
fn oracle_scripted_views_large() {
    let large: Vec<Case> = std::iter::once(glyph())
        .chain(tiger("oracle_scripted_views_large"))
        .collect();
    let mut s = Lockstep::new("scripted large", RendererKind::Cpu, true, true);
    for (c, case) in large.iter().enumerate() {
        run(std::slice::from_mut(&mut s), &large, &scripted(c, case, 6));
    }
    println!(
        "oracle_scripted_views_large: {} frames, {:?}",
        s.frames, s.seen
    );
    assert!(s.seen.shifted > 0 && s.seen.clipped > 0 && s.seen.errors > 0);
}

/// Seeded mixes on `cpu` with switches between `cpu` and `simd`: eight
/// seeds of 60 frames on the snippet and the clipped scene (unguarded,
/// guarded bare, guarded through a stage), two of 30 on Glyph and on
/// Tiger when present.
#[test]
fn oracle_seeded_mixes() {
    let small = [snippet(), clipped()];
    let pairs: Vec<(usize, &Case)> = small.iter().enumerate().collect();
    let kinds = [RendererKind::Cpu, RendererKind::Simd];
    let mut seen = Seen::default();
    for seed in 0..8 {
        for (staged, guarded) in [(false, false), (false, true), (true, true)] {
            let mut s = Lockstep::new(
                &format!("mix {seed} staged={staged} guarded={guarded}"),
                RendererKind::Cpu,
                staged,
                guarded,
            );
            run(
                std::slice::from_mut(&mut s),
                &small,
                &mix(seed, &pairs, 60, &kinds),
            );
            seen.add(s.seen);
        }
    }
    println!("oracle_seeded_mixes, small scenes: {seen:?}");
    assert!(
        seen.shifted > 0
            && seen.partial > 0
            && seen.stale > 0
            && seen.clipped > 0
            && seen.reguarded > 0
            && seen.culled > 0,
        "{seen:?}"
    );
    let mut seen = Seen::default();
    let large: Vec<Case> = std::iter::once(glyph())
        .chain(tiger("oracle_seeded_mixes"))
        .collect();
    for (c, case) in large.iter().enumerate() {
        for seed in 0..2 {
            let mut s = Lockstep::new(
                &format!("mix {seed} {}", case.scene.name),
                RendererKind::Cpu,
                true,
                true,
            );
            run(
                std::slice::from_mut(&mut s),
                &large,
                &mix(100 + seed, &[(c, case)], 30, &kinds),
            );
            seen.add(s.seen);
        }
    }
    println!("oracle_seeded_mixes, large scenes: {seen:?}");
    assert!(
        seen.shifted > 0 && seen.errors > 0 && seen.stale > 0,
        "{seen:?}"
    );
}

/// The oracle tests on `metal`: the scripted views and seeded mixes
/// (switching among `metal`, a new `metal` and `cpu`), with the frames'
/// bytes and the frame, flush and pool logs equal after every frame;
/// GPU, only with `SPINEXT_REQUIRE_METAL=1` (otherwise a skip line and a
/// pass).
#[test]
fn gpu_oracle_lockstep_metal() {
    if !metal_required("gpu_oracle_lockstep_metal") {
        return;
    }
    lockstep_all(
        "gpu_oracle_lockstep_metal",
        RendererKind::Metal,
        &[RendererKind::Metal, RendererKind::Metal, RendererKind::Cpu],
        3,
    );
}

/// The three renderers (R46): one sequence (the scripted views and a
/// seeded mix, with clears, no switches) on `cpu`, `simd` and, with
/// `SPINEXT_REQUIRE_METAL=1`, `metal`, each in lockstep with its oracle:
/// the same hits, misses and stale lists per frame, and the frames and
/// bytes equal `cpu`'s.
#[test]
fn three_renderers_decide_alike() {
    let mut kinds = vec![RendererKind::Cpu, RendererKind::Simd];
    if metal_required("three_renderers_decide_alike (metal part)") {
        kinds.push(RendererKind::Metal);
    }
    let sides = |what: &str| -> Vec<Lockstep> {
        kinds
            .iter()
            .map(|k| Lockstep::new(what, *k, true, true))
            .collect()
    };
    let small = [snippet(), clipped()];
    let pairs: Vec<(usize, &Case)> = small.iter().enumerate().collect();
    let mut s = sides("R46 small");
    for (c, case) in small.iter().enumerate() {
        run(&mut s, &small, &scripted(c, case, 4));
    }
    for seed in 0..3 {
        run(&mut s, &small, &mix(200 + seed, &pairs, 60, &[]));
    }
    let large: Vec<Case> = std::iter::once(glyph())
        .chain(tiger("three_renderers_decide_alike"))
        .collect();
    let mut s = sides("R46 large");
    for (c, case) in large.iter().enumerate() {
        run(&mut s, &large, &scripted(c, case, 4));
        run(&mut s, &large, &mix(300, &[(c, case)], 20, &[]));
    }
}

/// Gap 2 (design/015, "The five open points on design/014"): Paris-shaped
/// churn on `metal` through `spinext_retain::Layer` directly. Each frame
/// requests 4,000 small fills under keys no earlier frame used, so its
/// commit retires every raster of the frame before; `release_due` runs
/// right after the frame's `render_in_place`, before the render is
/// waited for. Each frame's pixels equal `cpu`'s (drawn through a second
/// layer), and the run must record releases made while a compaction
/// committed with that frame was in flight: the frame's render not yet
/// complete when `release_due` returns. Needs tl4's release that never
/// waits (step rl5). GPU, only with `SPINEXT_REQUIRE_METAL=1`.
#[test]
fn gpu_gap2_releases_across_a_compaction() {
    use spinext_core::{Fill, FillRule, Instance, Path, Point, Preparer, Rect, Transform};
    use spinext_cpu::CpuRenderer;
    use spinext_metal::renderer::MetalRenderer;
    use spinext_retain::Layer;

    if !metal_required("gpu_gap2_releases_across_a_compaction") {
        return;
    }
    const FILLS: u32 = 4000;
    const FRAMES: u32 = 12;
    const COLUMNS: u32 = 80;
    let size = LARGE;
    let fill = |f: u32, i: u32| -> Fill {
        let x = f64::from(i % COLUMNS) * 16.0 + 1.0 + f64::from(f % 5) * 0.75;
        let y = f64::from(i / COLUMNS) * 16.0 + 1.0 + f64::from(f % 3) * 0.5;
        let s = 4.0 + f64::from((i + f) % 7);
        let mut path = Path::new();
        path.move_to(x, y)
            .line_to(x + s, y + 0.5)
            .quad_to(Point::new(x + s + 2.0, y + s), Point::new(x + 0.5, y + s))
            .close();
        Fill {
            path,
            rule: FillRule::NonZero,
            transform: Transform::IDENTITY,
        }
    };
    let frame_of = |rasters: &[(RasterId, ())]| -> Frame {
        Frame {
            size,
            background: Color::WHITE,
            instances: rasters
                .iter()
                .enumerate()
                .map(|(i, (id, ()))| Instance {
                    raster: *id,
                    dx: 0,
                    dy: 0,
                    color: Color::new((i * 37 % 256) as u8, (i * 11 % 256) as u8, 90, 255),
                    opacity: 255,
                    clip: Rect::of_surface(size),
                    group: 0,
                })
                .collect(),
            groups: Vec::new(),
            damage: vec![Rect::of_surface(size)],
            paints: Vec::new(),
        }
    };
    let mut metal = MetalRenderer::new().expect("a Metal device");
    let mut cpu = CpuRenderer::new();
    let mut on_metal: Layer<(u32, u32)> = Layer::new();
    let mut on_cpu: Layer<(u32, u32)> = Layer::new();
    let (mut in_flight, mut released) = (0, 0);
    for f in 0..FRAMES {
        for i in 0..FILLS {
            let fl = fill(f, i);
            let make = |p: &mut Preparer| p.prepare(&fl).map(|pf| (pf, ()));
            on_metal.request((f, i), make).unwrap();
            on_cpu.request((f, i), make).unwrap();
        }
        let m = on_metal.commit(&mut metal).unwrap();
        let c = on_cpu.commit(&mut cpu).unwrap();
        assert_eq!((m.prepared, c.prepared), (FILLS as usize, FILLS as usize));
        let m_frame = frame_of(&m.rasters);
        let c_frame = frame_of(&c.rasters);
        let before = metal.pool_log().compactions;
        let token = metal
            .render_in_place(&m_frame, TileSize::T16, &m_frame.damage)
            .unwrap();
        on_metal.issued(token.value());
        let compacted = metal.pool_log().compactions > before;
        let n = on_metal.release_due(&mut metal).unwrap();
        released += n;
        // In flight at the release: the render that carries the frame's
        // compaction has still not completed when `release_due` returns
        // (today's `release` waits for every committed flush, so it has).
        if compacted && n > 0 && !token.is_complete() {
            in_flight += 1;
        }
        let mut want = Target::new(size);
        cpu.render(&c_frame, TileSize::T16, &mut want).unwrap();
        for id in on_cpu.take_retired() {
            cpu.release(id).unwrap();
        }
        let pixels = token.pixels();
        assert!(
            pixels == want.as_bytes(),
            "frame {f}: metal differs from cpu"
        );
    }
    let log = metal.pool_log();
    println!(
        "gap 2: {FRAMES} frames of {FILLS} fills, {released} released by release_due, {} \
         compactions, {in_flight} releases with a compaction in flight",
        log.compactions
    );
    assert!(log.compactions > 0, "no compaction ran");
    assert!(
        in_flight > 0,
        "no release was made while a compaction was in flight"
    );
}
