// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `damage` and `typing` units (design/010, "Measurement plan", sp1):
//! retained renders of damage-sized frames, back to back, so that a
//! change to the frame sort shows on the frames it is expected to move.
//!
//! - `damage:{scene}`: a multi-app scene (`glyph`, `line`, `paragraph`,
//!   each also `-rounded`) rendered over the 640 × 400 rectangle of the
//!   timing programs ([`super::window_damage`]).
//! - `typing:{granularity}`: steps [`TYPING_STEPS`] of S2's typing
//!   recording, as `spinext-metal/examples/timing.rs` makes them for
//!   `s4-timing.md` item 1: a multi-app desktop with Noto Sans from the
//!   corpus at the granularity, one character typed into the document
//!   window per frame, [`TYPING_FRAMES`] frames, each step with the
//!   damage the recording gives it. Without the corpus's Noto Sans the
//!   unit stops with an error: item 1's recordings were made with it, and
//!   synthetic glyphs would be other frames.
//!
//! Each frame gives two blocks, as the stage set's retained whole-surface
//! blocks: one on a renderer whose passes carry stage markers (rows
//! `gpu_cb`, `place`, `sort`, `segment`, `composite`, `span`,
//! `cb_outside_span`, `tick_ratio`), one on a renderer without markers
//! (row `gpu_cb_plain`); both also `frame_wall` and `frame_cpu`, the
//! measuring thread's wall and CPU time over `render()` (with the copy of
//! the damaged tiles back). The fills are rasterized once; every timed
//! frame renders the same frame into the same target. Each renderer's
//! bytes for the frame equal `cpu`'s before its block is timed.

use std::time::Instant;

use objc2::Message;
use spinext_core::{Rect, Renderer, Target};
use spinext_metal::renderer::testing::Hooks;
use spinext_testkit::multiapp::{
    Config, Granularity, Interaction, MultiApp, TextSource, WindowKind, noto_sans,
};
use spinext_testkit::scene::SceneDesc;

use super::host::{FrameFn, FrameOut, Host, Pace};
use super::stages::{
    check_equal, cpu_bytes, metal, multiapp, pixels_item, plain_measures, prepared,
    rasterize_scene, render_measures, with_damage,
};
use super::{
    DAMAGE_640X400, DAMAGE_STEP, TYPING_FRAMES, TYPING_STEPS, retained_block, typing_subject,
    window_damage,
};

/// `damage` as item 1's `damage_rects` column writes it: `WxH@X,Y` each,
/// `;`-separated.
///
/// ```
/// use spinext_core::Rect;
/// use spinext_timing::workloads::damage_rects_text;
/// let r = [Rect::new(394, 161, 402, 174), Rect::new(399, 159, 403, 177)];
/// assert_eq!(damage_rects_text(&r), "8x13@394,161;4x18@399,159");
/// ```
pub fn damage_rects_text(damage: &[Rect]) -> String {
    damage
        .iter()
        .map(|r| format!("{}x{}@{},{}", r.x1 - r.x0, r.y1 - r.y0, r.x0, r.y0))
        .collect::<Vec<_>>()
        .join(";")
}

/// Steps [`TYPING_STEPS`] of S2's typing recording at `granularity`
/// (`glyph`, `line` or `paragraph`), in that order, each scene with its
/// step's damage: item 1's `recording_step("typing", g, step)` for each
/// step, from one recording. An error when the corpus has no Noto Sans.
pub fn typing_steps(granularity: &str) -> Result<Vec<SceneDesc>, String> {
    let g = match granularity {
        "glyph" => Granularity::Glyph,
        "line" => Granularity::Line,
        "paragraph" => Granularity::Paragraph,
        other => return Err(format!("no granularity {other}")),
    };
    let font = noto_sans().ok_or(
        "typing: the corpus has no Noto Sans, with which S2's recordings were made; \
         the typing steps cannot be reproduced",
    )?;
    let mut app = MultiApp::new(Config {
        text: TextSource::Font(font),
        granularity: g,
        ..Config::default()
    })
    .map_err(|e| format!("typing: Noto Sans: {e:?}"))?;
    let doc = app
        .window_of(WindowKind::Document)
        .ok_or("typing: no document window")?;
    let recording = app.interact(
        Interaction::Type {
            window: doc,
            chars: 1,
        },
        TYPING_FRAMES,
    );
    TYPING_STEPS
        .iter()
        .map(|&step| {
            recording
                .sequence
                .steps
                .get(step - 1)
                .map(|s| s.scene.clone())
                .ok_or_else(|| format!("typing: the recording has no step {step}"))
        })
        .collect()
}

/// The `damage` unit of `scene`: its two blocks over the 640 × 400
/// rectangle.
pub(super) fn damage_part(h: &mut Host<'_>, scene: &str) -> Result<(), String> {
    let size = h.size();
    let [x0, y0, x1, y1] = window_damage(size.width, size.height);
    let desc = with_damage(&multiapp(scene, size)?, vec![Rect::new(x0, y0, x1, y1)]);
    retained_pair(h, scene, DAMAGE_640X400, &desc, None)
}

/// The `typing` unit of `granularity`: two blocks per step.
pub(super) fn typing_part(h: &mut Host<'_>, granularity: &str) -> Result<(), String> {
    let steps = typing_steps(granularity)?;
    for (&step, desc) in TYPING_STEPS.iter().zip(&steps) {
        if desc.frame.size != h.size() {
            return Err(format!(
                "typing: the recording's surface is {}x{}, the run's {}x{}",
                desc.frame.size.width,
                desc.frame.size.height,
                h.size().width,
                h.size().height
            ));
        }
        let text = format!(
            "text from Noto Sans; damage {}",
            damage_rects_text(&desc.frame.damage)
        );
        retained_pair(
            h,
            &typing_subject(granularity, step),
            DAMAGE_STEP,
            desc,
            Some(text),
        )?;
    }
    Ok(())
}

/// The sampled block and the block without markers of `desc`'s frame
/// (with its damage), named by [`retained_block`]. Each block's `note`
/// item gives the frame's instances, the keys placed, the candidates and
/// the sort passes of each render pass (and `extra`, when given).
fn retained_pair(
    h: &mut Host<'_>,
    subject: &str,
    damage: &str,
    desc: &SceneDesc,
    extra: Option<String>,
) -> Result<(), String> {
    let (tile, samples) = (h.tile(), h.params.b2b_samples);
    let size = desc.frame.size;
    let cpu = cpu_bytes(desc, tile)?;
    let (ids, list) = prepared(desc)?;
    for sampled in [true, false] {
        let block = retained_block(subject, damage, sampled);
        let mut r = metal(&block)?;
        r.set_probe(sampled)?;
        let device = r.device().retain();
        let rasters = rasterize_scene(&mut r, &ids, &list).map_err(|e| format!("{block}: {e}"))?;
        let frame = desc
            .to_frame(&rasters)
            .map_err(|f| format!("{block}: no raster for {f:?}"))?;
        let mut target = Target::new(size);
        r.take_render_times();
        r.render(&frame, tile, &mut target)
            .map_err(|e| format!("{block}: {e:?}"))?;
        check_equal(&block, target.as_bytes(), &cpu)?;
        let keys: u32 = r.take_render_times().iter().map(|p| p.keys).sum();
        let log = r.key_log();
        let mut note = format!(
            "{} instances, {keys} keys, {} candidates, sort passes {:?}",
            desc.frame.instances.len(),
            log.candidates,
            log.passes.iter().map(|p| p.sort_passes).collect::<Vec<_>>()
        );
        if let Some(e) = &extra {
            note = format!("{note}; {e}");
        }
        let mut items = pixels_item("equal to cpu");
        items.push(("note".to_string(), note));
        h.block(
            block,
            Pace::B2b,
            samples,
            &device,
            &mut FrameFn(|| {
                let c0 = crate::profile::thread_cpu_ns().unwrap_or(0);
                let t0 = Instant::now();
                r.render(&frame, tile, &mut target)
                    .map_err(|e| format!("{e:?}"))?;
                // The test aid's spin (`--busy-loop`), inside the timed region.
                super::busy::spin("frame", t0);
                let wall = t0.elapsed().as_secs_f64() * 1e6;
                let c1 = crate::profile::thread_cpu_ns().unwrap_or(0);
                let mut out: FrameOut = if sampled {
                    render_measures(&mut r)?
                } else {
                    plain_measures(&mut r)
                };
                out.rows.push(("frame_wall".to_string(), wall));
                out.rows
                    .push(("frame_cpu".to_string(), c1.saturating_sub(c0) as f64 / 1e3));
                Ok(out)
            }),
            items,
        )?;
    }
    Ok(())
}
