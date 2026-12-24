// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the effects of the cards cost, for the demo's title (design/035,
//! section 2): what they are charged, what the frame made of them, and how
//! long the GPU took.
//!
//! Only who asks pays. A [`super::play::Player`] keeps a [`Report`] after
//! `keep_report(true)` alone, and only a frame drawn through
//! [`Costs::frame`] asks the passes for times. The timing blocks do neither:
//! what they time is what the demo draws when nobody asks.

use shapeland_effects::{
    Amount, Decisions, FrameCost, NodeId, NodeWork, Reason, Refusal, Timed, Times,
};
use spinext_effects::{CostError, MetalPasses};

use super::PAGE;

/// The charges, the refusals and the work of a frame that did not fail.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    /// What was decided of its effects and shadows, with what each is
    /// charged, drawn or not.
    pub decisions: Decisions,
    /// What was made for each one that is drawn, once each.
    pub work: Vec<NodeWork>,
}

/// Who knows how long the passes of a frame took: the calls of
/// [`MetalPasses`] by these names, which say what each does.
pub trait Timers {
    /// What is asked of the passes from here on is of `frame`.
    fn start_frame(&mut self, frame: u64);

    /// The frame was made, with this `work`.
    fn end_frame(&mut self, work: Vec<NodeWork>) -> Option<FrameCost>;

    /// The frame failed.
    fn give_up_frame(&mut self);

    /// The frames whose times have become known.
    fn take_costs(&mut self) -> Result<Vec<FrameCost>, CostError>;
}

impl Timers for MetalPasses {
    fn start_frame(&mut self, frame: u64) {
        MetalPasses::start_frame(self, frame);
    }

    fn end_frame(&mut self, work: Vec<NodeWork>) -> Option<FrameCost> {
        MetalPasses::end_frame(self, work)
    }

    fn give_up_frame(&mut self) {
        MetalPasses::give_up_frame(self);
    }

    fn take_costs(&mut self) -> Result<Vec<FrameCost>, CostError> {
        MetalPasses::take_costs(self)
    }
}

/// The timers of passes on the CPU, which have no times to give.
#[derive(Debug, Default)]
pub struct Untimed {
    /// The frame being made.
    frame: Option<u64>,
}

impl Timers for Untimed {
    fn start_frame(&mut self, frame: u64) {
        self.frame = Some(frame);
    }

    fn end_frame(&mut self, work: Vec<NodeWork>) -> Option<FrameCost> {
        let times = Times::Unavailable;
        self.frame
            .take()
            .map(|frame| FrameCost { frame, work, times })
    }

    fn give_up_frame(&mut self) {
        self.frame = None;
    }

    fn take_costs(&mut self) -> Result<Vec<FrameCost>, CostError> {
        Ok(Vec::new())
    }
}

/// Something that draws frames with effects.
pub trait Costed {
    /// The timers of its passes; `None` if it has no effects.
    fn timers(&mut self) -> Option<&mut dyn Timers>;

    /// The report of the last frame built; `None` if that failed or none is
    /// kept.
    fn report(&self) -> Option<&Report>;
}

/// The costs of the frames drawn through it, for a text.
#[derive(Debug, Default)]
pub struct Costs {
    /// The frames started, whose count is the last one's number. The scene's
    /// own numbers would not do: a frame of a scene at rest is drawn again
    /// under the same number, for another tile size say, and its times could
    /// not be told from those before.
    started: u64,
    /// The last frame; `None` if it failed.
    last: Option<(u64, Report)>,
    /// The latest frame whose times are not pending, and they.
    times: Option<(u64, Times)>,
    /// The latest frame whose times were lost, until a later one's come.
    lost: Option<CostError>,
}

impl Costs {
    /// Draws a frame of `of` by `draw`, asking what it costs. All that can
    /// make the frame fail belongs in `draw`, up to the present and the
    /// release of what it no longer needs: here alone is it said whether the
    /// frame is ended or given up, by the one result, so no way out of
    /// `draw` can leave the frame open. An open frame would keep its command
    /// buffers and take the next one's times for its own.
    ///
    /// The error is `draw`'s. Times that are lost are no error of the frame,
    /// which is as good on the screen without them; [`Self::text`] tells of
    /// them.
    pub fn frame<P: Costed, T, E>(
        &mut self,
        of: &mut P,
        draw: impl FnOnce(&mut P) -> Result<T, E>,
    ) -> Result<T, E> {
        self.started += 1;
        let frame = self.started;
        if let Some(timers) = of.timers() {
            timers.start_frame(frame);
        }
        let drawn = draw(of);
        // A frame that was built and then failed, in its render say, has a
        // report: the result decides, and not that.
        let report = drawn.as_ref().ok().and_then(|_| of.report().cloned());
        self.last = None;
        if let Some(timers) = of.timers() {
            match report {
                Some(report) => {
                    let ended = timers.end_frame(report.work.clone());
                    self.last = Some((frame, report));
                    ended.into_iter().for_each(|cost| self.hear(cost));
                }
                None => timers.give_up_frame(),
            }
            self.take(timers);
        }
        drawn
    }

    /// Takes every time that is known, those of frames before this one too:
    /// the passes keep a frame's command buffers until they are taken.
    fn take(&mut self, timers: &mut dyn Timers) {
        // An error takes its frame away, so this ends.
        loop {
            match timers.take_costs() {
                Ok(known) => {
                    known.into_iter().for_each(|cost| self.hear(cost));
                    break;
                }
                Err(lost) => self.lost = Some(lost),
            }
        }
    }

    /// Notes the times of `cost`, unless they are pending or a later frame's
    /// are here: one that made nothing has its times at once, and may be told
    /// of before one that the GPU is still at.
    fn hear(&mut self, cost: FrameCost) {
        let FrameCost { frame, times, .. } = cost;
        let is_later = self.times.as_ref().is_none_or(|(last, _)| *last < frame);
        if times != Times::Pending && is_later {
            self.times = Some((frame, times));
            self.lost.take_if(|lost| lost.frame < frame);
        }
    }

    /// The costs in plain words, on one line: charges and work of the last
    /// frame, what of it is not drawn with its effect and why, and the last
    /// times known, with the frame they are of. The scene is one session, so
    /// its scratch, the largest, is charged once.
    pub fn text(&self) -> String {
        let Some((frame, Report { decisions, work })) = &self.last else {
            return "no costs of a frame that failed".into();
        };
        let charges = || decisions.charges.iter().map(|c| c.charge);
        let scratch = charges().map(|c| c.scratch).max().unwrap_or(0);
        let charged = amounts(
            total(charges().map(|c| c.area)),
            total(charges().map(|c| c.passes)),
            total(charges().map(|c| c.images)).saturating_add(scratch),
        );
        let made = amounts(
            total(work.iter().map(|w| w.area)),
            total(work.iter().map(|w| w.passes)),
            total(work.iter().map(|w| w.bytes)),
        );
        let mut parts = vec![format!(
            "costs of frame {frame}: charged {charged}; made {made}"
        )];
        parts.extend(decisions.refusals.iter().map(refused));
        parts.push(self.times_text());
        parts.extend(self.lost.as_ref().map(ToString::to_string));
        parts.join("; ")
    }

    /// The times, and what they are part of. The title's GPU time is the
    /// renderer's times and the passes' together, and the renderer times the
    /// renders of a blur's input as well: every time here is in it already.
    /// The text says so, lest a reader add them up twice.
    fn times_text(&self) -> String {
        let (frame, times) = match &self.times {
            None | Some((_, Times::Pending)) => return "GPU times not known yet".into(),
            Some((_, Times::Unavailable)) => {
                return "no GPU times: the CPU makes the effects, in the frame's time".into();
            }
            Some((frame, Times::Known(times))) => (frame, times),
        };
        if times.is_empty() {
            return format!("no GPU time for effects in frame {frame}: nothing was made");
        }
        // Those of one name together, in the order of the first of each.
        let mut sums: Vec<(Timed, f64)> = Vec::new();
        for time in times {
            match sums.iter_mut().find(|(of, _)| *of == time.of) {
                Some((_, sum)) => *sum += time.seconds,
                None => sums.push((time.of, time.seconds)),
            }
        }
        let part = |(of, seconds): &(Timed, f64)| format!("{} {:.2} ms", timed(of), seconds * 1e3);
        let parts: Vec<String> = sums.iter().map(part).collect();
        format!(
            "of the gpu time of frame {frame}: {}, the rest for the frame itself",
            parts.join(", ")
        )
    }
}

/// The sum. A shadow that no image can hold is charged all the same, up to
/// nearly `u64::MAX` bytes, so two of them are more than fits.
fn total(parts: impl Iterator<Item = u64>) -> u64 {
    parts.fold(0, u64::saturating_add)
}

/// An area, passes and bytes.
fn amounts(area: u64, passes: u64, bytes: u64) -> String {
    let megabytes = bytes as f64 / 1e6;
    format!("{area} px, {passes} passes, {megabytes:.2} MB")
}

/// The name of a node of the scene.
fn name(node: NodeId) -> String {
    let cards = PAGE.len() as u64;
    match node.0 {
        card if card < cards => format!("the shadow of card {card}"),
        panel if panel == cards => "the panel".into(),
        _ => "the glass".into(),
    }
}

/// What a time is of.
fn timed(of: &Timed) -> String {
    match of {
        Timed::SecondRender { node, .. } => {
            format!("drawing again what is beneath {}", name(*node))
        }
        Timed::FragmentRender { node, .. } => format!("drawing {} to blur it", name(*node)),
        Timed::Blur { node, .. } => format!("blurring for {}", name(*node)),
        Timed::Shadows => "all shadows".into(),
        Timed::Copies => "copying kept images".into(),
    }
}

/// What is not drawn, or drawn without its blur, and why.
fn refused(refusal: &Refusal) -> String {
    let (why, unit) = match refusal.reason {
        Reason::Limit(Amount::Area) => ("the area limit", "px"),
        Reason::Limit(Amount::Passes) => ("the limit of passes", "passes"),
        Reason::Limit(Amount::Backdrops) => ("the limit of backdrops", "backdrops"),
        Reason::Limit(Amount::Bytes) => ("the limit of bytes", "bytes"),
        Reason::Memory => ("the display's bytes", "bytes"),
        Reason::Depth => ("effects too deep in one another", ""),
        Reason::Size => ("its size", ""),
        Reason::Transform => ("its transform", ""),
        Reason::Capture => ("the capture", ""),
        Reason::Renderer => ("a renderer without images", ""),
    };
    let short = refusal.short.map_or(String::new(), |short| {
        format!(" (needs {} {unit}, {} left)", short.needed, short.left)
    });
    let is_shadow = refusal.node.0 < PAGE.len() as u64;
    let how = if is_shadow { "left out" } else { "not blurred" };
    format!("{} {how}: {why}{short}", name(refusal.node))
}
