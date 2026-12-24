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
    Amount, Decisions, FrameCost, NodeId, NodeWork, Reason, Refusal, Short, Timed, Times,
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

/// Something that draws frames with effects.
pub trait Costed {
    /// The timers of its passes; `None` if there are no GPU times, since the
    /// CPU makes its effects.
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
    /// The last frame; `None` if it failed or has no report.
    last: Option<(u64, Report)>,
    /// The latest frame whose times are not pending, and they.
    times: Option<(u64, Times)>,
    /// The latest frame whose times were lost, if it is later than that one.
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
        match (of.timers(), &report) {
            (Some(timers), Some(report)) => {
                let ended = timers.end_frame(report.work.clone());
                ended.into_iter().for_each(|cost| self.hear(cost));
            }
            (Some(timers), None) => timers.give_up_frame(),
            (None, _) => self.times = Some((frame, Times::Unavailable)),
        }
        if let Some(timers) = of.timers() {
            self.take(timers);
        }
        self.last = report.map(|report| (frame, report));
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
                // Not beside the times of a frame that made nothing, which
                // are there before this one's are lost.
                Err(lost) if self.is_later(lost.frame) => self.lost = Some(lost),
                Err(_) => {}
            }
        }
    }

    /// Notes the times of `cost`, unless they are pending or a later frame's
    /// are here: one that made nothing has its times at once, and may be told
    /// of before one that the GPU is still at.
    fn hear(&mut self, cost: FrameCost) {
        let FrameCost { frame, times, .. } = cost;
        if times != Times::Pending && self.is_later(frame) {
            self.times = Some((frame, times));
            self.lost.take_if(|lost| lost.frame < frame);
        }
    }

    /// Whether `frame` came after the one whose times are here.
    fn is_later(&self, frame: u64) -> bool {
        self.times.as_ref().is_none_or(|(last, _)| *last < frame)
    }

    /// The costs in plain words, on one line for a window's title; `None` if
    /// there are none, of a frame that failed or whose report was not kept.
    ///
    /// A title is cut off at its end, so what somebody looks for comes first:
    /// the effects that are not drawn, then the times, then what this frame
    /// made, and last the charge, which hardly changes. The scene is one
    /// session, so its scratch, the largest, is charged once.
    pub fn text(&self) -> Option<String> {
        let (frame, Report { decisions, work }) = self.last.as_ref()?;
        let mut parts: Vec<String> = decisions.refusals.iter().map(refused).collect();
        parts.push(self.times_text(*frame));
        let made = [
            total(work.iter().map(|w| w.area)),
            total(work.iter().map(|w| w.passes)),
            total(work.iter().map(|w| w.bytes)),
        ];
        parts.push(format!("made in this frame: {}", amounts(made)));
        let charges = || decisions.charges.iter().map(|c| c.charge);
        let scratch = charges().map(|c| c.scratch).max().unwrap_or(0);
        let charged = [
            total(charges().map(|c| c.area)),
            total(charges().map(|c| c.passes)),
            total(charges().map(|c| c.images)).saturating_add(scratch),
        ];
        parts.push(format!("charged, drawn or not: {}", amounts(charged)));
        Some(parts.join("; "))
    }

    /// The latest times, in the title of `frame`, and what they are part of.
    /// The title's GPU time is the renderer's times and the passes' together,
    /// and the renderer times the renders of a blur's input as well: every
    /// time here is in it already. The text says "of the gpu time", lest a
    /// reader add them to it.
    fn times_text(&self, frame: u64) -> String {
        // Lost times are always later than those known.
        if let Some(lost) = &self.lost {
            return format!("gpu time of the effects lost: {}", lost.reason);
        }
        let (of, times) = match &self.times {
            None | Some((_, Times::Pending)) => {
                return "gpu time of the effects not known yet".into();
            }
            Some((_, Times::Unavailable)) => return "effects made by the CPU".into(),
            Some((of, Times::Known(times))) => (*of, times),
        };
        // Those of one name together, in the order of the first of each.
        let mut sums: Vec<(String, f64)> = Vec::new();
        for time in times {
            let name = timed(time.of);
            match sums.iter_mut().find(|(of, _)| *of == name) {
                Some((_, sum)) => *sum += time.seconds,
                None => sums.push((name, time.seconds)),
            }
        }
        let part = |(name, seconds): &(String, f64)| format!("{name} {:.2} ms", seconds * 1e3);
        let mut parts = sums.iter().map(part).collect::<Vec<_>>().join(", ");
        if parts.is_empty() {
            parts = "nothing for effects".into();
        }
        let when = match frame.saturating_sub(of) {
            0 => String::new(),
            1 => " of the frame before".into(),
            n => format!(" {n} frames ago"),
        };
        format!("of the gpu time{when}: {parts}")
    }
}

/// The sum. A shadow that no image can hold is charged all the same, up to
/// nearly `u64::MAX` bytes, so two of them are more than fits.
fn total(parts: impl Iterator<Item = u64>) -> u64 {
    parts.fold(0, u64::saturating_add)
}

/// An area, passes and bytes.
fn amounts([area, passes, bytes]: [u64; 3]) -> String {
    let megabytes = bytes as f64 / 1e6;
    format!("{area} px, {passes} passes, {megabytes:.2} MB")
}

/// The name of a node of the scene, for who sees the window and not the code.
fn name(node: NodeId) -> String {
    let cards = PAGE.len() as u64;
    match node.0 {
        card if card < cards => format!("the shadow of card {card}"),
        panel if panel == cards => "the blurred panel".into(),
        _ => "the frosted glass".into(),
    }
}

/// Whom a time is for. The render of what a panel blurs and the blur are one
/// to who asks what the panel takes; the records have them apart.
fn timed(of: Timed) -> String {
    match of {
        Timed::SecondRender { node, .. }
        | Timed::FragmentRender { node, .. }
        | Timed::Blur { node, .. } => name(node),
        Timed::Shadows => "all shadows".into(),
        Timed::Copies => "copies of images".into(),
    }
}

/// What is not drawn, or drawn without its blur, and why.
fn refused(refusal: &Refusal) -> String {
    let short = |unit: &str, of: &str| match refusal.short {
        Some(Short { needed, left }) => format!("needs {needed} {unit}, {left} left of {of}"),
        None => format!("over {of}"),
    };
    let why = match refusal.reason {
        Reason::Limit(Amount::Area) => short("px", "the limit"),
        Reason::Limit(Amount::Passes) => short("passes", "the limit"),
        Reason::Limit(Amount::Backdrops) => short("frosted panels", "the limit"),
        Reason::Limit(Amount::Bytes) => short("bytes", "the limit"),
        Reason::Memory => short("bytes", "the memory allowed for this display"),
        Reason::Depth => "too many effects inside one another".into(),
        Reason::Size => "too large".into(),
        Reason::Transform => "turned or skewed".into(),
        Reason::Capture => "not shown in a capture".into(),
        Reason::Renderer => "this renderer holds no images".into(),
    };
    let is_shadow = refusal.node.0 < PAGE.len() as u64;
    let how = if is_shadow {
        "left out"
    } else {
        "without its blur"
    };
    format!("{} {how}: {why}", name(refusal.node))
}
