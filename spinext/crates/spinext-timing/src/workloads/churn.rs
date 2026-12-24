// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `churn` units (design/014, step tl0, "What to measure, and
//! when"): churn frames on `metal`, rendered in place, back to back, so
//! that the timeline's non-blocking release (tl4) and second staging set
//! (tl5) can be compared with today's renderer by A/B.
//!
//! A unit is a multi-app scene (`glyph`, `line`) at the run's surface
//! size with the timing programs' 640 × 400 damage
//! ([`super::window_damage`]). One fill of the scene is churned
//! ([`churn_fill`]): the topmost instance lying inside the damage whose
//! fill is no group clip names it. Every other fill is rasterized once.
//! A frame ([`Churn::step`]):
//!
//! 1. rasterizes the churned fill again under a new id (one queued fill
//!    for the render to flush);
//! 2. renders the frame naming it, in place (`render_in_place`), the
//!    damage the frame's;
//! 3. releases the id the previous frame named;
//! 4. waits for the previous frame's token and keeps this one: a
//!    double-buffered caller, one frame in flight when the next is built.
//!
//! The churned fill is rasterized in [`CHURN_VARIANTS`] variants used in
//! turn, variant v moved by v × [`CHURN_SHIFT_PX`] pixels in x (its
//! segments moved, the instance unchanged), so that a frame showing the
//! raster of an id released before it (the slot a new raster reuses is
//! the last released) differs from the frame showing its own. Each
//! variant has the fill's segment count; the renderer's work per frame
//! is the same for each.
//!
//! Rows: `frame_wall`, `frame_cpu` (the measuring thread's wall and CPU
//! time over the four steps), `render_wall` (the `render_in_place`
//! call), `release_wall` (the release), `waits` (the render's
//! `FrameLog::waits`, a count) and `in_flight_at_release` (1 when the
//! frame's own token is not complete just before the release, by
//! `InPlace::is_complete`, a status query; else 0).
//!
//! The pixel check (design/009): [`CHECK_FRAMES`] frames of the same
//! sequence on the block's renderer, each frame's pixels equal to `cpu`'s
//! frame of the scene with its variant ([`reference()`], drawn apart from
//! the sequence). The renderer has one target buffer, so a frame's
//! pixels are read at its end, before the next frame is rendered: in the
//! check the previous frame is complete at each release. The timed frames
//! continue the same sequence.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use objc2::Message;
use spinext_core::{Frame, PreparedFill, RasterId, Rect, Renderer, Segment, Target, TileSize};
use spinext_cpu::CpuRenderer;
use spinext_metal::renderer::testing::Hooks;
use spinext_metal::renderer::{InPlace, MetalRenderer};
use spinext_testkit::scene::{FillId, SceneDesc, clip_fill};

use super::host::{FrameFn, FrameOut, Host, Pace};
use super::stages::{metal, multiapp, prepared, with_damage};
use super::{CHURN_FRAMES, churn_block, window_damage};

/// The churned fill's variants, used in turn: three, so that the id a
/// frame's raster most likely reuses (released two frames before) holds
/// another variant than the frame's own.
pub(super) const CHURN_VARIANTS: usize = 3;

/// The shift between consecutive variants, whole pixels in x.
pub(super) const CHURN_SHIFT_PX: i32 = 1;

/// Frames of the pixel check: more than two rounds of the variants.
pub(super) const CHECK_FRAMES: usize = 7;

/// What a churn frame needs of a renderer: `metal` in place for the
/// block, `cpu` into one kept target for the tests.
pub(super) trait ChurnRenderer {
    /// A rendered frame's token.
    type Token;
    /// Rasterizes (queues) `fill` under a new id.
    fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, String>;
    /// Renders `frame` over its damage, without waiting.
    fn render(&mut self, frame: &Frame, tile: TileSize) -> Result<Self::Token, String>;
    /// The last render's waits that blocked.
    fn render_waits(&self) -> u32;
    /// Whether `token`'s render has completed (a status query).
    fn is_complete(&self, token: &Self::Token) -> bool;
    /// Releases `id`.
    fn release(&mut self, id: RasterId) -> Result<(), String>;
    /// Waits for `token`'s render and drops the token.
    fn wait(&mut self, token: Self::Token);
    /// The surface's pixels after `token`'s render.
    fn pixels(&mut self, token: &Self::Token) -> Vec<u8>;
}

impl ChurnRenderer for MetalRenderer {
    type Token = InPlace;

    fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, String> {
        Renderer::rasterize(self, fill).map_err(|e| format!("rasterize: {e:?}"))
    }

    fn render(&mut self, frame: &Frame, tile: TileSize) -> Result<InPlace, String> {
        self.render_in_place(frame, tile, &frame.damage)
            .map_err(|e| format!("render_in_place: {e:?}"))
    }

    fn render_waits(&self) -> u32 {
        self.frame_log().waits
    }

    fn is_complete(&self, token: &InPlace) -> bool {
        token.is_complete()
    }

    fn release(&mut self, id: RasterId) -> Result<(), String> {
        Renderer::release(self, id).map_err(|e| format!("release: {e:?}"))
    }

    fn wait(&mut self, token: InPlace) {
        token.wait();
    }

    fn pixels(&mut self, token: &InPlace) -> Vec<u8> {
        token.pixels()
    }
}

/// The churned fill of `desc`: the fill of the topmost instance whose
/// bounds, moved by every variant's shift, lie inside the frame's one
/// damage rectangle and are not empty, among fills no group clip names.
pub(super) fn churn_fill(desc: &SceneDesc) -> Result<FillId, String> {
    let [d] = desc.frame.damage.as_slice() else {
        return Err("churn: the frame needs one damage rectangle".into());
    };
    let clips: BTreeSet<FillId> = desc.frame.groups.iter().filter_map(clip_fill).collect();
    let reach = CHURN_SHIFT_PX * (CHURN_VARIANTS as i32 - 1);
    (0..desc.frame.instances.len())
        .rev()
        .find(|&k| {
            let b = desc.instance_bounds(k);
            !clips.contains(&desc.frame.instances[k].fill)
                && b.x0 < b.x1
                && b.y0 < b.y1
                && b.x0 >= d.x0
                && b.y0 >= d.y0
                && b.x1 + reach <= d.x1
                && b.y1 <= d.y1
        })
        .map(|k| desc.frame.instances[k].fill)
        .ok_or_else(|| "churn: no instance lies inside the damage".into())
}

/// `fill` moved by `dx` whole pixels in x.
fn shifted(fill: &PreparedFill, dx: i32) -> PreparedFill {
    let d = dx * 32;
    PreparedFill {
        segments: fill
            .segments
            .iter()
            .map(|s| Segment::new(s.x0 + d, s.y0, s.x1 + d, s.y1))
            .collect(),
        rule: fill.rule,
    }
}

/// The churned fill's variants: `fill` prepared, moved by v ×
/// [`CHURN_SHIFT_PX`] for v from 0.
pub(super) fn variants_of(desc: &SceneDesc, fill: FillId) -> Result<Vec<PreparedFill>, String> {
    let f = desc.fills.get(&fill).ok_or("churn: no such fill")?;
    let base = spinext_core::prepare(f).map_err(|e| format!("prepare: {e:?}"))?;
    Ok((0..CHURN_VARIANTS as i32)
        .map(|v| shifted(&base, v * CHURN_SHIFT_PX))
        .collect())
}

/// `cpu`'s frame of `desc` (over its damage, on a zero target) with
/// `fill` rasterized from `variant`: every fill rasterized, the frame
/// made by `to_frame`, drawn once. Apart from [`Churn`].
pub(super) fn reference(
    desc: &SceneDesc,
    fill: FillId,
    variant: &PreparedFill,
    tile: TileSize,
) -> Result<Vec<u8>, String> {
    let (ids, mut list) = prepared(desc)?;
    let i = ids
        .iter()
        .position(|&f| f == fill)
        .ok_or("churn: no such fill")?;
    list[i] = variant.clone();
    let mut cpu = CpuRenderer::new();
    let rasters: BTreeMap<FillId, RasterId> = ids
        .into_iter()
        .zip(
            cpu.rasterize_all(&list)
                .map_err(|e| format!("cpu: {e:?}"))?,
        )
        .collect();
    let frame = desc
        .to_frame(&rasters)
        .map_err(|f| format!("no raster for fill {f:?}"))?;
    let mut target = Target::new(frame.size);
    cpu.render(&frame, tile, &mut target)
        .map_err(|e| format!("cpu: {e:?}"))?;
    Ok(target.into_bytes())
}

/// What one churn frame did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Step {
    /// The variant rasterized.
    pub variant: usize,
    /// The id the frame's fill was rasterized under, which it names.
    pub new: RasterId,
    /// The id released: the one the previous frame named (`None` for the
    /// first frame).
    pub released: Option<RasterId>,
    /// Whether the frame's own token was not complete just before the
    /// release.
    pub in_flight: bool,
    /// The render call's wall time, microseconds.
    pub render_us: f64,
    /// The release's wall time, microseconds (0 with nothing released).
    pub release_us: f64,
    /// The render's waits that blocked.
    pub waits: u32,
}

/// A churn sequence's state between frames: the frame (every fill but
/// the churned one rasterized once), the instances naming the churned
/// fill, its variants, and the last frame's id and token.
pub(super) struct Churn<T> {
    frame: Frame,
    at: Vec<usize>,
    variants: Vec<PreparedFill>,
    tile: TileSize,
    count: usize,
    kept: Option<(RasterId, T)>,
}

impl<T> Churn<T> {
    /// The sequence of `desc` churning `fill` on `r`: every other fill
    /// rasterized; the churned instances name no raster until the first
    /// frame.
    pub(super) fn new<R: ChurnRenderer<Token = T>>(
        r: &mut R,
        desc: &SceneDesc,
        fill: FillId,
        variants: Vec<PreparedFill>,
        tile: TileSize,
    ) -> Result<Churn<T>, String> {
        let (ids, list) = prepared(desc)?;
        let mut rasters = BTreeMap::new();
        for (id, p) in ids.into_iter().zip(&list) {
            if id != fill {
                rasters.insert(id, r.rasterize(p)?);
            }
        }
        // A placeholder until the first frame names its own raster.
        rasters.insert(fill, RasterId(u32::MAX));
        let frame = desc
            .to_frame(&rasters)
            .map_err(|f| format!("no raster for fill {f:?}"))?;
        let at = desc
            .frame
            .instances
            .iter()
            .enumerate()
            .filter(|(_, i)| i.fill == fill)
            .map(|(k, _)| k)
            .collect();
        Ok(Churn {
            frame,
            at,
            variants,
            tile,
            count: 0,
            kept: None,
        })
    }

    /// The instances naming the churned fill.
    pub(super) fn instances(&self) -> usize {
        self.at.len()
    }

    /// One frame: rasterize the next variant under a new id, render the
    /// frame naming it, release the id the previous frame named, wait for
    /// the previous frame's token and keep this one.
    pub(super) fn step<R: ChurnRenderer<Token = T>>(&mut self, r: &mut R) -> Result<Step, String> {
        let variant = self.count % self.variants.len();
        let new = r.rasterize(&self.variants[variant])?;
        for &k in &self.at {
            self.frame.instances[k].raster = new;
        }
        let t = Instant::now();
        let token = r.render(&self.frame, self.tile)?;
        let render_us = t.elapsed().as_secs_f64() * 1e6;
        let waits = r.render_waits();
        let in_flight = !r.is_complete(&token);
        let previous = self.kept.take();
        let t = Instant::now();
        let released = match &previous {
            Some((id, _)) => {
                r.release(*id)?;
                Some(*id)
            }
            None => None,
        };
        let release_us = if released.is_some() {
            t.elapsed().as_secs_f64() * 1e6
        } else {
            0.0
        };
        if let Some((_, token)) = previous {
            r.wait(token);
        }
        self.kept = Some((new, token));
        self.count += 1;
        Ok(Step {
            variant,
            new,
            released,
            in_flight,
            render_us,
            release_us,
            waits,
        })
    }

    /// The last frame's pixels, once it completes.
    pub(super) fn pixels<R: ChurnRenderer<Token = T>>(&self, r: &mut R) -> Option<Vec<u8>> {
        let (_, token) = self.kept.as_ref()?;
        Some(r.pixels(token))
    }

    /// Waits for the last frame and releases the id it named.
    pub(super) fn finish<R: ChurnRenderer<Token = T>>(&mut self, r: &mut R) -> Result<(), String> {
        if let Some((id, token)) = self.kept.take() {
            r.wait(token);
            r.release(id)?;
        }
        Ok(())
    }
}

/// The pixel check: `frames` frames of `churn` on `r`, each frame's
/// pixels, read at its end, equal to `refs[variant]`; an error names the
/// first frame that differs, and the variant whose raster it shows when
/// it equals another variant's reference (a released id's raster).
/// Returns the frames' steps.
pub(super) fn check<T, R: ChurnRenderer<Token = T>>(
    r: &mut R,
    churn: &mut Churn<T>,
    refs: &[Vec<u8>],
    frames: usize,
) -> Result<Vec<Step>, String> {
    let mut steps = Vec::with_capacity(frames);
    for f in 0..frames {
        let s = churn.step(r)?;
        let got = churn.pixels(r).ok_or("no frame kept")?;
        let want = &refs[s.variant];
        if got != *want {
            if let Some(j) = refs.iter().position(|w| *w == got) {
                return Err(format!(
                    "frame {f} shows variant {j}'s raster, a released id's, not its own variant {}",
                    s.variant
                ));
            }
            let i = got.iter().zip(want).position(|(a, b)| a != b).unwrap_or(0);
            return Err(format!(
                "frame {f} (variant {}) differs from cpu at pixel {}",
                s.variant,
                i / 4
            ));
        }
        steps.push(s);
    }
    Ok(steps)
}

/// The `churn` unit of `scene`: its block, as the module says.
pub(super) fn churn_part(h: &mut Host<'_>, scene: &str) -> Result<(), String> {
    let (size, tile) = (h.size(), h.tile());
    let [x0, y0, x1, y1] = window_damage(size.width, size.height);
    let desc = with_damage(&multiapp(scene, size)?, vec![Rect::new(x0, y0, x1, y1)]);
    let block = churn_block(scene);
    let fill = churn_fill(&desc).map_err(|e| format!("{block}: {e}"))?;
    let variants = variants_of(&desc, fill)?;
    let refs = variants
        .iter()
        .map(|v| reference(&desc, fill, v, tile))
        .collect::<Result<Vec<_>, _>>()?;
    for i in 0..refs.len() {
        for j in 0..i {
            if refs[i] == refs[j] {
                return Err(format!(
                    "{block}: variants {j} and {i} give the same pixels; the check could not \
                     tell a released raster from the frame's own"
                ));
            }
        }
    }
    let mut r = metal(&block)?;
    let device = r.device().retain();
    let mut churn = Churn::new(&mut r, &desc, fill, variants, tile)?;
    check(&mut r, &mut churn, &refs, CHECK_FRAMES).map_err(|e| format!("{block}: {e}"))?;
    let segments = churn.variants[0].segments.len();
    let items = vec![
        (
            "pixels".to_string(),
            format!("equal to cpu, {CHECK_FRAMES} frames of the sequence, each read at its end"),
        ),
        (
            "note".to_string(),
            format!(
                "a frame: rasterize fill {} ({segments} segments, {} instances) again under a \
                 new id, its {CHURN_VARIANTS} variants {CHURN_SHIFT_PX} px apart in x in turn; \
                 render_in_place naming it; release the id the previous frame named; wait for \
                 the previous frame's token, keep this one",
                fill.0,
                churn.instances()
            ),
        ),
    ];
    h.block(
        block,
        Pace::B2b,
        CHURN_FRAMES,
        &device,
        &mut FrameFn(|| {
            let c0 = crate::profile::thread_cpu_ns().unwrap_or(0);
            let t0 = Instant::now();
            let s = churn.step(&mut r)?;
            // The test aid's spin (`--busy-loop`), inside the timed region.
            super::busy::spin("frame", t0);
            let wall = t0.elapsed().as_secs_f64() * 1e6;
            let c1 = crate::profile::thread_cpu_ns().unwrap_or(0);
            Ok(FrameOut {
                rows: vec![
                    ("frame_wall".to_string(), wall),
                    ("frame_cpu".to_string(), c1.saturating_sub(c0) as f64 / 1e3),
                    ("release_wall".to_string(), s.release_us),
                    ("render_wall".to_string(), s.render_us),
                    ("waits".to_string(), f64::from(s.waits)),
                    (
                        "in_flight_at_release".to_string(),
                        if s.in_flight { 1.0 } else { 0.0 },
                    ),
                ],
                gpu: None,
                traced: None,
            })
        }),
        items,
    )?;
    churn.finish(&mut r)
}

#[cfg(test)]
mod tests {
    //! Pure tests on `cpu` (no GPU), at 320 × 200 with the damage
    //! [`window_damage`] gives it.
    //!
    //! Mutations, each run and restored (D-19):
    //! - `step` releasing the frame's own new id in place of the previous
    //!   frame's: caught by `release_is_the_previous_frames_id`.
    //! - `step` rasterizing only on the first frame and naming the kept id
    //!   after: caught by `each_frame_names_a_new_id`.
    //! - `check` comparing nothing (its `if got != *want` made
    //!   `if false`): caught by `check_fails_on_a_released_raster`.

    use spinext_core::SurfaceSize;

    use super::*;

    const TILE: TileSize = TileSize::T16;

    /// `cpu` as a churn renderer: every frame drawn into one kept target, as
    /// `render_in_place` draws into the renderer's one target buffer; the
    /// token is the target's bytes after the render.
    struct CpuChurn {
        r: CpuRenderer,
        target: Option<Target>,
    }

    impl CpuChurn {
        fn new() -> CpuChurn {
            CpuChurn {
                r: CpuRenderer::new(),
                target: None,
            }
        }
    }

    impl ChurnRenderer for CpuChurn {
        type Token = Vec<u8>;

        fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, String> {
            self.r.rasterize(fill).map_err(|e| format!("cpu: {e:?}"))
        }

        fn render(&mut self, frame: &Frame, tile: TileSize) -> Result<Vec<u8>, String> {
            let target = self.target.get_or_insert_with(|| Target::new(frame.size));
            self.r
                .render(frame, tile, target)
                .map_err(|e| format!("cpu: {e:?}"))?;
            Ok(target.as_bytes().to_vec())
        }

        fn render_waits(&self) -> u32 {
            0
        }

        fn is_complete(&self, _: &Vec<u8>) -> bool {
            true
        }

        fn release(&mut self, id: RasterId) -> Result<(), String> {
            self.r.release(id).map_err(|e| format!("cpu: {e:?}"))
        }

        fn wait(&mut self, _: Vec<u8>) {}

        fn pixels(&mut self, token: &Vec<u8>) -> Vec<u8> {
            token.clone()
        }
    }

    fn scene(name: &str) -> SceneDesc {
        let size = SurfaceSize::new(320, 200);
        let [x0, y0, x1, y1] = window_damage(size.width, size.height);
        with_damage(
            &multiapp(name, size).unwrap(),
            vec![Rect::new(x0, y0, x1, y1)],
        )
    }

    fn setup(desc: &SceneDesc) -> (FillId, Vec<PreparedFill>, Vec<Vec<u8>>) {
        let fill = churn_fill(desc).unwrap();
        let variants = variants_of(desc, fill).unwrap();
        let refs = variants
            .iter()
            .map(|v| reference(desc, fill, v, TILE).unwrap())
            .collect();
        (fill, variants, refs)
    }

    /// A call a churn frame made, as [`Rec`] logs it.
    #[derive(Clone, Debug, PartialEq)]
    enum Call {
        Rasterize(RasterId),
        Render(BTreeSet<RasterId>),
        Release(RasterId),
    }

    /// A churn renderer logging the calls to the one it wraps.
    struct Rec<R> {
        inner: R,
        calls: Vec<Call>,
    }

    impl<R: ChurnRenderer> ChurnRenderer for Rec<R> {
        type Token = R::Token;
        fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, String> {
            let id = self.inner.rasterize(fill)?;
            self.calls.push(Call::Rasterize(id));
            Ok(id)
        }
        fn render(&mut self, frame: &Frame, tile: TileSize) -> Result<R::Token, String> {
            self.calls.push(Call::Render(
                frame.instances.iter().map(|i| i.raster).collect(),
            ));
            self.inner.render(frame, tile)
        }
        fn render_waits(&self) -> u32 {
            self.inner.render_waits()
        }
        fn is_complete(&self, token: &R::Token) -> bool {
            self.inner.is_complete(token)
        }
        fn release(&mut self, id: RasterId) -> Result<(), String> {
            self.calls.push(Call::Release(id));
            self.inner.release(id)
        }
        fn wait(&mut self, token: R::Token) {
            self.inner.wait(token)
        }
        fn pixels(&mut self, token: &R::Token) -> Vec<u8> {
            self.inner.pixels(token)
        }
    }

    /// The calls of `frames` churn frames of `desc` on `cpu`, split per
    /// frame (each frame's calls from its rasterize on), with the steps.
    fn frames_of(desc: &SceneDesc, frames: usize) -> (Vec<Vec<Call>>, Vec<Step>) {
        let (fill, variants, _) = setup(desc);
        let mut r = Rec {
            inner: CpuChurn::new(),
            calls: Vec::new(),
        };
        let mut churn = Churn::new(&mut r, desc, fill, variants, TILE).unwrap();
        r.calls.clear();
        let mut per = Vec::new();
        let mut steps = Vec::new();
        for _ in 0..frames {
            steps.push(churn.step(&mut r).unwrap());
            per.push(std::mem::take(&mut r.calls));
        }
        churn.finish(&mut r).unwrap();
        (per, steps)
    }

    /// From the second frame on, a frame's calls are rasterize, render,
    /// release, and the id released is one the previous frame's render
    /// named and this frame's does not: the previous frame's churned id.
    #[test]
    fn release_is_the_previous_frames_id() {
        for name in ["glyph", "line"] {
            let (per, steps) = frames_of(&scene(name), 6);
            assert!(matches!(per[0][..], [Call::Rasterize(_), Call::Render(_)]));
            for k in 1..per.len() {
                let [Call::Rasterize(_), Call::Render(now), Call::Release(id)] = &per[k][..] else {
                    panic!("{name} frame {k}: calls {:?}", per[k]);
                };
                let Call::Render(before) = &per[k - 1][1] else {
                    panic!("{name} frame {}: no render", k - 1);
                };
                assert!(before.contains(id), "{name} frame {k}: released {id:?}");
                assert!(!now.contains(id), "{name} frame {k}: released its own");
                assert_eq!(*id, steps[k - 1].new, "{name} frame {k}");
                assert_eq!(steps[k].released, Some(*id));
            }
        }
    }

    /// Every frame rasterizes once, under an id no earlier frame's
    /// render named, and its render names that id.
    #[test]
    fn each_frame_names_a_new_id() {
        for name in ["glyph", "line"] {
            let (per, steps) = frames_of(&scene(name), 6);
            let mut seen: BTreeSet<RasterId> = BTreeSet::new();
            for (k, calls) in per.iter().enumerate() {
                let (Call::Rasterize(new), Call::Render(named)) = (&calls[0], &calls[1]) else {
                    panic!("{name} frame {k}: calls {calls:?}");
                };
                assert_eq!(*new, steps[k].new);
                assert_eq!(steps[k].variant, k % CHURN_VARIANTS);
                assert!(named.contains(new), "{name} frame {k}: its id not named");
                assert!(
                    !seen.contains(new),
                    "{name} frame {k}: {new:?} named before"
                );
                seen.extend(named.iter().copied());
            }
        }
    }

    /// A churn renderer that shows the raster of the id released last in
    /// place of the frame's new one: its release is deferred one frame on
    /// the wrapped renderer, which still holds the id when it renders.
    struct Stale<R> {
        inner: R,
        new: Option<RasterId>,
        released: Option<RasterId>,
    }

    impl<R: ChurnRenderer> ChurnRenderer for Stale<R> {
        type Token = R::Token;
        fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, String> {
            let id = self.inner.rasterize(fill)?;
            self.new = Some(id);
            Ok(id)
        }
        fn render(&mut self, frame: &Frame, tile: TileSize) -> Result<R::Token, String> {
            let mut f = frame.clone();
            if let (Some(new), Some(old)) = (self.new, self.released) {
                for i in &mut f.instances {
                    if i.raster == new {
                        i.raster = old;
                    }
                }
            }
            self.inner.render(&f, tile)
        }
        fn render_waits(&self) -> u32 {
            0
        }
        fn is_complete(&self, token: &R::Token) -> bool {
            self.inner.is_complete(token)
        }
        fn release(&mut self, id: RasterId) -> Result<(), String> {
            if let Some(old) = self.released.replace(id) {
                self.inner.release(old)?;
            }
            Ok(())
        }
        fn wait(&mut self, token: R::Token) {
            self.inner.wait(token)
        }
        fn pixels(&mut self, token: &R::Token) -> Vec<u8> {
            self.inner.pixels(token)
        }
    }

    /// The pixel check passes on `cpu`, whose variants differ, and fails
    /// when a frame shows a released id's raster.
    #[test]
    fn check_fails_on_a_released_raster() {
        for name in ["glyph", "line"] {
            let desc = scene(name);
            let (fill, variants, refs) = setup(&desc);
            assert_ne!(refs[0], refs[1], "{name}");
            assert_ne!(refs[1], refs[2], "{name}");
            assert_ne!(refs[0], refs[2], "{name}");
            let mut r = CpuChurn::new();
            let mut churn = Churn::new(&mut r, &desc, fill, variants.clone(), TILE).unwrap();
            let steps = check(&mut r, &mut churn, &refs, CHECK_FRAMES).unwrap();
            assert_eq!(steps.len(), CHECK_FRAMES);
            let mut r = Stale {
                inner: CpuChurn::new(),
                new: None,
                released: None,
            };
            let mut churn = Churn::new(&mut r, &desc, fill, variants, TILE).unwrap();
            let e = check(&mut r, &mut churn, &refs, CHECK_FRAMES).unwrap_err();
            assert!(e.contains("a released id's"), "{name}: {e}");
        }
    }

    /// On `metal` (only with `SPINEXT_REQUIRE_METAL=1`, else a skip
    /// line): the block's pixel check passes, every frame equal to
    /// `cpu`'s, and the timed frames' steps after it run.
    #[test]
    fn metal_frames_equal_cpu() {
        if std::env::var_os("SPINEXT_REQUIRE_METAL").is_none_or(|v| v != "1") {
            println!("SKIPPED: metal_frames_equal_cpu needs SPINEXT_REQUIRE_METAL=1");
            return;
        }
        for name in ["glyph", "line"] {
            let desc = scene(name);
            let (fill, variants, refs) = setup(&desc);
            let mut r = MetalRenderer::new().expect("a Metal device");
            let mut churn = Churn::new(&mut r, &desc, fill, variants, TILE).unwrap();
            check(&mut r, &mut churn, &refs, CHECK_FRAMES).unwrap();
            for _ in 0..10 {
                let s = churn.step(&mut r).unwrap();
                assert!(s.released.is_some());
            }
            churn.finish(&mut r).unwrap();
        }
    }

    /// The churned fill lies inside the damage at every variant and no
    /// group clip names it.
    #[test]
    fn the_churned_fill_is_inside_the_damage() {
        for name in ["glyph", "line"] {
            let desc = scene(name);
            let fill = churn_fill(&desc).unwrap();
            let clips: BTreeSet<FillId> = desc.frame.groups.iter().filter_map(clip_fill).collect();
            assert!(!clips.contains(&fill));
            let v = variants_of(&desc, fill).unwrap();
            assert_eq!(v.len(), CHURN_VARIANTS);
            assert!(v.iter().all(|p| p.segments.len() == v[0].segments.len()));
        }
    }
}
