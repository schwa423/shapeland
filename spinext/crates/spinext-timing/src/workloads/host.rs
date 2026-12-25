// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The hosts' shared loop: the measuring thread's profile per block, the
//! b2b loop, the paced sleep and, in the window (`app`), the display
//! link's updates with the present after each frame; the per-sample reads
//! around each timed frame, and the calibration probes.

use std::hint::black_box;
use std::time::{Duration, Instant};

use objc2::rc::autoreleasepool;
use spinext_metal::metal::Device;

use spinext_metal::metal::Buffer;
use spinext_metal::renderer::testing::sample_clocks;
use spinext_trace::span;

use super::busy::{self, plan_item};
use super::display::{decide_update, missed_deadline, update_slot};
use super::gpu_probe::{GpuProbe, WorkFactor};
use super::grid::{Action, Grid, GridState, after, missed_slot, next_action, probe_slots_in};
use super::{
    BlockResult, FrameObs, Params, ProbeObs, ProbeWhen, Profile, Unit, bench_blocks, bench_second,
    churn, damage, flat, flat_bench, flat_frame, flat_metal, flush_overlap, image_cover,
    is_flat_bench, paced, prepare, shared_levels, stages, ticks_to_seconds, xform,
};
use crate::profile::{
    self, Membership, PolicyReadback, QosClass, TimeConstraint, Timebase, Workgroup,
};
use crate::trace::clocks::Pair;
use crate::trace::gpu;
use crate::trace::session::Tracer;
use crate::window::Display;
use crate::{Item, Unavailable};

/// The longest a display-paced block waits for one display update.
const UPDATE_LIMIT: Duration = Duration::from_secs(1);

/// Dependent multiply-adds of the CPU probe (as `paced_cpu.rs`'s loop).
const LOOP: u32 = 20_000;
/// b2b warm-up, as `stage_timing.rs`: at least this many frames ...
const WARM_MIN: usize = 30;
/// ... and this long, until the median of the last `WARM_WINDOW` is
/// within `WARM_TOLERANCE` of the `WARM_WINDOW` before, at most
/// `WARM_MAX`.
const WARM_MIN_TIME: Duration = Duration::from_millis(500);
const WARM_MAX: Duration = Duration::from_secs(2);
const WARM_WINDOW: usize = 8;
const WARM_TOLERANCE: f64 = 0.03;

/// What one timed frame returns: its rows' values in microseconds, and
/// its render's GPU start and end (host seconds) when one was recorded.
pub(super) struct FrameOut {
    pub rows: Vec<(String, f64)>,
    pub gpu: Option<(f64, f64)>,
    /// The GPU work its trace shows: `timed_frame_as`'s alone, and only
    /// while the tracer records.
    pub traced: Option<gpu::Work>,
}

/// A block's frames: untimed setup before each frame, and the frame.
pub(super) trait Frames {
    /// Work before each frame, outside its wall span (in a paced block,
    /// before the sleep to the frame's slot).
    fn setup(&mut self) -> Result<(), String> {
        Ok(())
    }
    /// One frame or sample.
    fn frame(&mut self) -> Result<FrameOut, String>;
    /// Makes the trace buffers of the worker threads of the renderer the
    /// block times, so that no traced frame does (design/021, section 3).
    /// Called once in a traced run, before the warm-up. Nothing (the
    /// default) for a renderer without such threads.
    fn make_trace_buffers(&self) {}
    /// What the last frame left to present: the target buffer it
    /// rendered into, complete, and `cpu`'s pixels for the same frame.
    /// `None` (the default) for frames that present nothing.
    fn presentable(&self) -> Option<(&Buffer, &[u8])> {
        None
    }
}

/// [`Frames`] from a closure, with no setup.
pub(super) struct FrameFn<F>(pub F);

impl<F: FnMut() -> Result<FrameOut, String>> Frames for FrameFn<F> {
    fn frame(&mut self) -> Result<FrameOut, String> {
        (self.0)()
    }
}

/// The busy loop of one block ([`busy`]): the fraction set on the
/// measuring thread before the first timed frame, and turned off after
/// the last.
struct Busy {
    fraction: f64,
    started: bool,
}

impl Busy {
    fn new(fraction: f64) -> Busy {
        Busy {
            fraction,
            started: false,
        }
    }

    /// Sets the measuring thread's fraction, once, before the first timed
    /// frame.
    fn start(&mut self) {
        if self.fraction > 0.0 && !self.started {
            self.started = true;
            busy::set_fraction(self.fraction);
        }
    }

    /// Turns the loop off; with `--busy-loop`, the block's item
    /// ([`plan_item`]) naming the spans that spun.
    fn finish(&mut self) -> Option<String> {
        let spans = busy::take_spans();
        busy::set_fraction(0.0);
        (self.fraction > 0.0).then(|| plan_item(self.fraction, &spans))
    }
}

/// A block's cadence.
#[derive(Clone, Copy, Debug)]
pub(super) enum Pace {
    /// Back to back after the warm-up `stage_timing.rs` uses.
    B2b,
    /// One frame slot every `period_ns`, started by a sleep; `warmup`
    /// frames at the cadence first.
    Paced { period_ns: u64, warmup: usize },
    /// One frame slot per display update, in the window; each frame
    /// presented after it; `warmup` frames at the cadence first.
    Display { warmup: usize },
}

/// Returns the calling thread to the standard policy when dropped, so
/// that it leaves the time-constraint policy on every path out of a
/// block, an error's included.
struct StandardOnDrop;

impl Drop for StandardOnDrop {
    fn drop(&mut self) {
        let _ = profile::set_standard_policy();
    }
}

fn show<T: std::fmt::Display>(i: &Item<T>) -> String {
    match i {
        Ok(v) => v.to_string(),
        Err(e) => e.to_string(),
    }
}

fn tc_show(r: &Item<PolicyReadback<TimeConstraint>>) -> String {
    match r {
        Ok(p) if p.is_default => format!("default ({})", p.value),
        Ok(p) => p.value.to_string(),
        Err(e) => e.to_string(),
    }
}

fn now() -> u64 {
    profile::now_ticks().unwrap_or(0)
}

/// The fixed loop of `LOOP` dependent multiply-adds.
fn fixed_loop() -> f64 {
    let mut x = black_box(1.0f64);
    for _ in 0..LOOP {
        x = black_box(x * 1.000_000_1 + 0.000_000_1);
    }
    x
}

/// A pair of the CPU's and `device`'s clocks read now, for the tracer.
fn read_clocks(device: &Device) -> Option<Pair> {
    Pair::read(|| {
        let p = sample_clocks(device);
        (p.cpu, p.gpu)
    })
}

/// The host of one run's blocks, on the measuring thread.
pub(super) struct Host<'w> {
    pub params: Params,
    profile: Profile,
    tb: Timebase,
    display_period_ns: u64,
    factor: WorkFactor,
    probe: Option<GpuProbe>,
    workgroup: Option<&'w Workgroup>,
    display: Option<&'w mut Display>,
    pub blocks: Vec<BlockResult>,
    /// The run's trace, with `--trace` or `--trace-discard` (design/021).
    pub tracer: Option<Tracer>,
}

impl Host<'_> {
    /// Tests: a command-line host with `params` under [`Profile::V1`]
    /// (no workgroup, no policy), its b2b period 8,333,333 ns.
    #[cfg(test)]
    pub(super) fn for_tests(params: Params) -> Result<Host<'static>, String> {
        Ok(Host {
            params,
            profile: Profile::V1,
            tb: profile::timebase().map_err(|e| e.to_string())?,
            display_period_ns: 8_333_333,
            factor: WorkFactor::One,
            probe: None,
            workgroup: None,
            display: None,
            blocks: Vec::new(),
            tracer: Tracer::start(&params)?,
        })
    }

    /// The tile size of the parameters.
    pub fn tile(&self) -> spinext_core::TileSize {
        match self.params.tile {
            4 => spinext_core::TileSize::T4,
            8 => spinext_core::TileSize::T8,
            _ => spinext_core::TileSize::T16,
        }
    }

    /// The surface size of the parameters.
    pub fn size(&self) -> spinext_core::SurfaceSize {
        spinext_core::SurfaceSize::new(self.params.width, self.params.height)
    }

    /// Whether the host is the window's: its paced full redraws run
    /// display-paced and are presented.
    pub fn windowed(&self) -> bool {
        self.display.is_some()
    }

    fn sleep_until(&self, ticks: u64) {
        let n = now();
        if ticks > n {
            std::thread::sleep(Duration::from_nanos(self.tb.ticks_to_ns(ticks - n)));
        }
    }

    fn ensure_probe(&mut self, device: &Device) -> Result<(), String> {
        if self.probe.as_ref().is_none_or(|p| !p.is_on(device)) {
            self.probe = Some(GpuProbe::new(device)?);
        }
        Ok(())
    }

    /// One calibration probe: the fixed loop timed by thread CPU time,
    /// then the GPU kernel timed by its command buffer.
    fn probe(&self, when: ProbeWhen, index: u32) -> Result<ProbeObs, String> {
        let probe = self.probe.as_ref().ok_or("no GPU probe")?;
        let wall_start = now();
        let c0 = profile::thread_cpu_ns().ok();
        black_box(fixed_loop());
        let c1 = profile::thread_cpu_ns().ok();
        let g = probe.run(self.factor)?;
        let wall_end = now();
        Ok(ProbeObs {
            when,
            index,
            cpu_loop_ns: c0.zip(c1).map(|(a, b)| b.saturating_sub(a)),
            gpu: Some((g.start, g.end)),
            wall_start,
            wall_end,
        })
    }

    /// One frame with the per-sample reads around it, and when it is
    /// `timed` (no warm-up frame) and the run is traced, its root slice.
    fn observe(
        &self,
        frames: &mut dyn Frames,
        paced: bool,
        sample: u32,
        timed: bool,
    ) -> Result<FrameObs, String> {
        let tracer = self.tracer.as_ref().filter(|_| timed);
        let cpu_start = profile::cpu_number().ok();
        let process_start = if paced {
            profile::process_cpu_time().ok()
        } else {
            None
        };
        if let Some(t) = tracer {
            t.record(true);
        }
        let mut root = span!("frame", sample = sample);
        let c0 = profile::thread_cpu_ns().ok();
        let wall_start = now();
        let out = autoreleasepool(|_| frames.frame())?;
        let wall_end = now();
        let c1 = profile::thread_cpu_ns().ok();
        let thread_cpu_ns = c0.zip(c1).map(|(a, b)| b.saturating_sub(a));
        if let Some(t) = tracer {
            let wall_ns = self.tb.ticks_to_ns(wall_end.saturating_sub(wall_start));
            root.arg("host_wall_us", wall_ns as f64 / 1e3);
            root.arg("host_cpu_us", thread_cpu_ns.unwrap_or(0) as f64 / 1e3);
            drop(root);
            // After the frame's slice and its reads.
            if let Some(w) = out.traced {
                t.gpu_work(w);
            }
            t.record(false);
        }
        let cpu_end = profile::cpu_number().ok();
        let process_end = if paced {
            profile::process_cpu_time().ok()
        } else {
            None
        };
        Ok(FrameObs {
            sample,
            rows: out.rows,
            wall_start,
            wall_end,
            thread_cpu_ns,
            cpu_start,
            cpu_end,
            process_start,
            process_end,
            gpu: out.gpu,
        })
    }

    /// A display-paced block's warm-up and timed frames (`counts`) on the
    /// display's updates, its layer checked to be on the block's device, each frame presented, its cadence probes
    /// pushed to `out.0` and its timed frames to `out.1`, by
    /// [`super::display`]'s rules; returns the block's paced items.
    /// Its frames' rows gain `present` (the present's wall time, encode to
    /// completion), `present_gpu` (its command buffer's GPU time),
    /// `display_period` (the update's target presentation time less the
    /// previous update's, absent for the block's first) and
    /// `deadline_slack` (the update's `targetTimestamp` less the end of
    /// the present, negative for a missed frame), microseconds. A
    /// workgroup interval, when joined, runs from the update's taking to
    /// the end of the present, its deadline the update's
    /// `targetTimestamp`. `out.2` gathers the warm-up frames' rows and sets
    /// the spin before the first timed frame.
    fn display_paced(
        &self,
        (display, device): (&mut Display, &Device),
        name: &str,
        counts: (usize, usize),
        frames: &mut dyn Frames,
        membership: Option<&Membership<'_>>,
        out: (&mut Vec<ProbeObs>, &mut Vec<FrameObs>, &mut Busy),
    ) -> Result<Vec<(String, String)>, String> {
        let (warmup, samples) = counts;
        let (probes, obs, busy) = out;
        let total = warmup + samples;
        let every = u64::from(self.params.probe_every);
        let tb = self.tb;
        display.begin(device)?;
        let period_s = display.period_s();
        // Each update is taken by a frame, a probe or a skip, and a block
        // takes at most `2 * total + 1` actions (`grid`); updates ignored
        // as stale are bounded too, so a block that cannot finish stops.
        let max_updates = 4 * (2 * total + 1) + 240;
        let mut st = GridState::START;
        let (mut done, mut cadence, mut deferred) = (0usize, 0u32, 0u32);
        let (mut missed, mut skipped, mut interval_errors) = (0u32, 0u64, 0u32);
        let (mut updates, mut late, mut stale) = (0usize, 0u32, 0u32);
        let mut presentations: Vec<f64> = Vec::new();
        frames.setup()?;
        while done < total || st.owed {
            if updates >= max_updates {
                return Err(format!(
                    "{name}: {updates} display updates without finishing the block \
                     ({done} frames, {late} late updates, {stale} stale)"
                ));
            }
            let u = display
                .next(UPDATE_LIMIT)
                .map_err(|e| format!("{name}: {e}"))?;
            updates += 1;
            let taken = now();
            let is_late = ticks_to_seconds(tb, taken) > u.target_s;
            let previous = presentations.last().copied();
            presentations.push(u.presentation_s);
            let decision = update_slot(presentations[0], period_s, u.presentation_s)
                .and_then(|slot| decide_update(every, &st, slot, is_late));
            let Some(d) = decision else {
                stale += 1;
                continue;
            };
            skipped += d.skipped_before;
            match d.action {
                Action::Skip => {
                    skipped += 1;
                    late += u32::from(is_late);
                }
                Action::Probe { deferred: owed } => {
                    probes.push(self.probe(ProbeWhen::Cadence, cadence)?);
                    cadence += 1;
                    deferred += u32::from(owed);
                }
                Action::Frame => {
                    let deadline = tb.ns_to_ticks((u.target_s * 1e9) as u64);
                    let started = membership.map(|m| m.interval_start(taken, deadline.max(taken)));
                    let sample = done.saturating_sub(warmup) as u32;
                    if done == warmup {
                        busy.start();
                    }
                    let mut o = self.observe(frames, true, sample, done >= warmup)?;
                    let (target, cpu) = frames
                        .presentable()
                        .ok_or_else(|| format!("{name}: a frame with nothing to present"))?;
                    let p0 = now();
                    let gpu = display.present(&u, target, cpu)?;
                    let p1 = now();
                    if let (Some(m), Some(s)) = (membership, &started) {
                        let finished = if s.is_ok() {
                            m.interval_finish()
                        } else {
                            Err(Unavailable::new("not started"))
                        };
                        if s.is_err() || finished.is_err() {
                            interval_errors += 1;
                        }
                    }
                    if done >= warmup {
                        let end_s = ticks_to_seconds(tb, p1);
                        let us = tb.ticks_to_ns(p1.saturating_sub(p0)) as f64 / 1e3;
                        o.rows.push(("present".to_string(), us));
                        o.rows
                            .push(("present_gpu".to_string(), (gpu.1 - gpu.0) * 1e6));
                        if let Some(prev) = previous {
                            o.rows.push((
                                "display_period".to_string(),
                                (u.presentation_s - prev) * 1e6,
                            ));
                        }
                        o.rows
                            .push(("deadline_slack".to_string(), (u.target_s - end_s) * 1e6));
                        if missed_deadline(end_s, u.target_s) {
                            missed += 1;
                        }
                        obs.push(o);
                    }
                    done += 1;
                    if done < total {
                        frames.setup()?;
                    }
                }
            }
            st = d.state;
        }
        let block_periods = display.record_periods(&presentations);
        let mut items = vec![
            ("period_ns", self.display_period_ns.to_string()),
            ("warmup_frames", warmup.to_string()),
            ("slots", st.next.to_string()),
            ("probe_slots", probe_slots_in(st.next, every).to_string()),
            ("probes_run", cadence.to_string()),
            ("probes_deferred", deferred.to_string()),
            ("skipped_slots", skipped.to_string()),
            ("missed_frames", missed.to_string()),
            ("display_updates", updates.to_string()),
            ("late_updates", late.to_string()),
            ("stale_updates", stale.to_string()),
            (
                "display_period_median_us",
                crate::stats::median(&block_periods)
                    .map_or_else(|| "-".to_string(), |p| format!("{:.1}", p * 1e6)),
            ),
        ];
        if membership.is_some() {
            items.push(("workgroup_interval_errors", interval_errors.to_string()));
        }
        Ok(items.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
    }

    /// Runs one block: in a traced run its workers' buffers
    /// ([`Frames::make_trace_buffers`]), the profile for its period, the
    /// probe before, the warm-up and `samples` timed frames at `pace`, the
    /// probe after, the profile read back, the standard policy again.
    /// `items` are the
    /// block's items so far (its pixel check); the host's are appended
    /// ([`BlockResult::items`] names them all).
    ///
    /// A paced block runs on [`super::grid`]'s grid, one slot in every
    /// `probe_every` a probe slot, by that module's rule (which states the
    /// exact rule, its guarantee on the probes run, and the bound): the
    /// grid's [`next_action`] decides each slot right after the previous
    /// action ends, the host sleeps to the slot's start and runs it. A
    /// probe owed for a skipped probe slot runs in the next slot taken,
    /// before a timed frame can take it, even after the last timed frame.
    /// The block ends when its warm-up and timed frames are done and no
    /// probe is owed: at most `2 * (warmup + samples) + 1` actions.
    ///
    /// With `--busy-loop` ([`busy`]), the loop is on from the first timed
    /// frame to the last, each spin sized from its own span.
    pub fn block(
        &mut self,
        name: String,
        pace: Pace,
        samples: usize,
        device: &Device,
        frames: &mut dyn Frames,
        mut items: Vec<(String, String)>,
    ) -> Result<(), String> {
        self.ensure_probe(device)?;
        if let Some(t) = self.tracer.as_mut().filter(|t| t.blocks.is_empty()) {
            t.clocks(read_clocks(device));
        }
        if self.tracer.is_some() {
            frames.make_trace_buffers();
        }
        let period_ns = match pace {
            Pace::B2b | Pace::Display { .. } => self.display_period_ns,
            Pace::Paced { period_ns, .. } => period_ns,
        };
        let period_ticks = self.tb.ns_to_ticks(period_ns).max(1);
        let mut item = |k: &str, v: String| items.push((k.to_string(), v));

        // The profile for this block.
        let guard = match self.profile {
            Profile::V1 => None,
            Profile::V2 => {
                let guard = StandardOnDrop;
                let period = u32::try_from(period_ticks)
                    .map_err(|_| format!("{name}: a period of {period_ticks} ticks"))?;
                let policy = TimeConstraint::for_period(period);
                let set = profile::set_time_constraint(&policy);
                item(
                    "time_constraint_set",
                    format!("{policy} ({})", show(&set.map(|_| "set"))),
                );
                Some(guard)
            }
        };
        let membership = match (self.profile, pace, self.workgroup) {
            (Profile::V2, Pace::Paced { .. } | Pace::Display { .. }, Some(w)) => Some(w.join()),
            _ => None,
        };
        if let Some(m) = &membership {
            item(
                "workgroup_join",
                match m {
                    Ok(_) => "joined".into(),
                    Err(e) => e.to_string(),
                },
            );
        }
        let membership = membership.and_then(Result::ok);

        let _clear = busy::ClearOnDrop;
        let mut busy = Busy::new(self.params.busy_fraction);
        let mut probes = vec![self.probe(ProbeWhen::Before, 0)?];
        let p0 = profile::process_cpu_time().ok();
        let mut obs = Vec::with_capacity(samples);
        match pace {
            Pace::B2b => {
                let start = Instant::now();
                let mut sums: Vec<f64> = Vec::new();
                loop {
                    frames.setup()?;
                    let out = autoreleasepool(|_| frames.frame())?;
                    sums.push(out.rows.iter().map(|(_, v)| v).sum());
                    let n = sums.len();
                    if n >= WARM_MIN.max(2 * WARM_WINDOW) && start.elapsed() >= WARM_MIN_TIME {
                        let last = crate::stats::median(&sums[n - WARM_WINDOW..]).unwrap_or(0.0);
                        let before =
                            crate::stats::median(&sums[n - 2 * WARM_WINDOW..n - WARM_WINDOW])
                                .unwrap_or(0.0);
                        if (last - before).abs() <= WARM_TOLERANCE * before {
                            break;
                        }
                    }
                    if start.elapsed() >= WARM_MAX {
                        break;
                    }
                }
                item("warmup_frames", sums.len().to_string());
                busy.start();
                for i in 0..samples {
                    frames.setup()?;
                    obs.push(self.observe(frames, false, i as u32, true)?);
                }
            }
            Pace::Paced { warmup, .. } => {
                let total = warmup + samples;
                let g = Grid {
                    start: now() + period_ticks,
                    period: period_ticks,
                    every: u64::from(self.params.probe_every),
                };
                let mut st = GridState::START;
                let (mut done, mut cadence, mut deferred) = (0usize, 0u32, 0u32);
                let (mut missed, mut skipped, mut interval_errors) = (0u32, 0u64, 0u32);
                frames.setup()?;
                loop {
                    let (k, action) = next_action(&g, &st, now());
                    if action == Action::Skip {
                        skipped += 1;
                        st = after(&st, k, action, g.every);
                        continue;
                    }
                    if done >= total && !st.owed {
                        break;
                    }
                    let start = g.slot_start(k);
                    self.sleep_until(start);
                    match action {
                        Action::Probe { deferred: late } => {
                            probes.push(self.probe(ProbeWhen::Cadence, cadence)?);
                            cadence += 1;
                            deferred += u32::from(late);
                        }
                        _ => {
                            let started = membership
                                .as_ref()
                                .map(|m| m.interval_start(start, start + period_ticks));
                            let sample = done.saturating_sub(warmup) as u32;
                            if done == warmup {
                                busy.start();
                            }
                            let o = self.observe(frames, true, sample, done >= warmup)?;
                            if let (Some(m), Some(s)) = (&membership, &started) {
                                let finished = if s.is_ok() {
                                    m.interval_finish()
                                } else {
                                    Err(Unavailable::new("not started"))
                                };
                                if s.is_err() || finished.is_err() {
                                    interval_errors += 1;
                                }
                            }
                            if done >= warmup {
                                if missed_slot(&g, k, o.wall_end) {
                                    missed += 1;
                                }
                                obs.push(o);
                            }
                            done += 1;
                            if done < total {
                                frames.setup()?;
                            }
                        }
                    }
                    st = after(&st, k, action, g.every);
                }
                item("period_ns", period_ns.to_string());
                item("warmup_frames", warmup.to_string());
                item("slots", st.next.to_string());
                item("probe_slots", probe_slots_in(st.next, g.every).to_string());
                item("probes_run", cadence.to_string());
                item("probes_deferred", deferred.to_string());
                item("skipped_slots", skipped.to_string());
                item("missed_frames", missed.to_string());
                if membership.is_some() {
                    item("workgroup_interval_errors", interval_errors.to_string());
                }
            }
            Pace::Display { warmup } => {
                let display = self
                    .display
                    .take()
                    .ok_or("a display-paced block outside the window")?;
                let r = self.display_paced(
                    (&mut *display, device),
                    &name,
                    (warmup, samples),
                    frames,
                    membership.as_ref(),
                    (&mut probes, &mut obs, &mut busy),
                );
                display.end();
                self.display = Some(display);
                for (k, v) in r? {
                    item(&k, v);
                }
            }
        }
        let busy_item = busy.finish();
        let p1 = profile::process_cpu_time().ok();
        probes.push(self.probe(ProbeWhen::After, 0)?);

        if let Some(b) = busy_item {
            item("busy_loop", b);
        }
        item("frames", obs.len().to_string());
        item(
            "p_share",
            match (p0, p1) {
                (Some(a), Some(b)) => b
                    .p_share_since(&a)
                    .map_or_else(|| "-".to_string(), |s| format!("{s:.4}")),
                _ => "unavailable".into(),
            },
        );
        item("qos", show(&profile::qos_self()));
        item("time_constraint", tc_show(&profile::time_constraint()));
        if let Some(m) = membership {
            m.leave();
        }
        if let Some(g) = guard {
            std::mem::forget(g);
            let left = profile::set_standard_policy();
            item(
                "time_constraint_left",
                format!(
                    "{} (standard policy set: {})",
                    tc_show(&profile::time_constraint()),
                    show(&left.map(|_| "ok"))
                ),
            );
            // A thread that has had a Mach policy set is refused a QoS
            // class afterwards (macOS 26.6.2: EPERM); the attempt and the
            // class read back are recorded.
            let set = profile::set_qos_self(QosClass::UserInteractive);
            item(
                "qos_left",
                format!(
                    "{} (user-interactive set: {})",
                    show(&profile::qos_self()),
                    show(&set.map(|_| "ok"))
                ),
            );
        }
        if let Some(t) = &mut self.tracer {
            t.clocks(read_clocks(device));
            t.end_block(&name);
        }
        self.blocks.push(BlockResult {
            name,
            frames: obs,
            probes,
            items,
        });
        Ok(())
    }
}

/// What a run's measuring thread yields: its blocks, and the thread's
/// own items (QoS set and read back, the policy at the end).
pub struct RunOutput {
    /// The blocks, in the order run.
    pub blocks: Vec<BlockResult>,
    /// The measuring thread's items, and in the window the host's.
    pub items: Vec<(String, String)>,
    /// Flags the host adds to the run's (the window's: `not-frontmost`,
    /// `occluded`, `readback-differs`).
    pub flags: Vec<String>,
    /// Rows `(item, value)` for `names.local.tsv` (D-41): in the window,
    /// the frontmost application whenever it was not the harness.
    pub names: Vec<(String, String)>,
    /// With `--readback`, whether the presented frame equalled `cpu`'s
    /// with red and blue swapped.
    pub readback: Option<bool>,
    /// With `--trace` or `--trace-discard`, what the blocks recorded.
    pub trace: Option<Tracer>,
}

/// Runs `units` in order on the calling thread (the measuring thread)
/// with `profile`: user-interactive QoS first; under V2, a workgroup for
/// the paced blocks and the time-constraint policy around each block,
/// left after each, also on an error. `display_period_ns` is the b2b
/// blocks' period under V2. Stops at the first error (a frame whose
/// pixels differ from `cpu`'s, a GPU error), with the block's name.
/// The process activity of V2 is the caller's (it is the process's).
pub fn run_units(
    units: &[Unit],
    params: &Params,
    profile: Profile,
    display_period_ns: u64,
) -> Result<RunOutput, String> {
    run_units_in(units, params, profile, display_period_ns, None)
}

/// [`run_units`] in the window's host when `display` is given: the paced
/// full redraws run display-paced and presented, the other blocks as on
/// the command line.
pub(crate) fn run_units_in(
    units: &[Unit],
    params: &Params,
    profile: Profile,
    display_period_ns: u64,
    display: Option<&mut Display>,
) -> Result<RunOutput, String> {
    let _standard = StandardOnDrop;
    let mut items = Vec::new();
    let set = profile::set_qos_self(QosClass::UserInteractive);
    items.push((
        "measuring_thread_qos".to_string(),
        format!(
            "{} (set: {})",
            show(&profile::qos_self()),
            show(&set.map(|_| "ok"))
        ),
    ));
    let tb = profile::timebase().map_err(|e| e.to_string())?;
    let factor = match params.probe_factor {
        1 => WorkFactor::One,
        2 => WorkFactor::Two,
        4 => WorkFactor::Four,
        f => return Err(format!("no probe work factor {f} (1, 2 or 4)")),
    };
    let workgroup = match profile {
        Profile::V2 => Some(Workgroup::create("spinext-timing run").map_err(|e| e.to_string())?),
        Profile::V1 => None,
    };
    let mut host = Host {
        params: *params,
        profile,
        tb,
        display_period_ns,
        factor,
        probe: None,
        workgroup: workgroup.as_ref(),
        display,
        blocks: Vec::new(),
        tracer: Tracer::start(params)?,
    };
    for unit in units {
        match unit {
            Unit::Flush => stages::flush_part(&mut host)?,
            Unit::Render(scene) => stages::render_part(&mut host, scene)?,
            Unit::StagePaced => stages::stage_paced_part(&mut host)?,
            Unit::Paced(scene) => paced::paced_full(&mut host, scene)?,
            Unit::B2bFull(scene) => paced::b2b_full(&mut host, scene)?,
            Unit::Prepare(scene) => prepare::prepare_part(&mut host, scene)?,
            Unit::Damage(scene) => damage::damage_part(&mut host, scene)?,
            Unit::Typing(g) => damage::typing_part(&mut host, g)?,
            Unit::Bench(u) => bench_blocks::bench_part(&mut host, u)?,
            Unit::Churn(scene) => churn::churn_part(&mut host, scene)?,
            Unit::Xform(points) => xform::xform_part(&mut host, *points)?,
            Unit::Flatten(u) if is_flat_bench(u) => flat_bench::flatten_part(&mut host, u)?,
            Unit::Place(u) if is_flat_bench(u) => flat_bench::place_part(&mut host, u)?,
            Unit::PrepareAlt(u) if is_flat_bench(u) => flat_bench::prepare_alt_part(&mut host, u)?,
            Unit::Flatten(scene) => flat::flatten_part(&mut host, scene)?,
            Unit::Place(scene) => flat::place_part(&mut host, scene)?,
            Unit::PrepareAlt(scene) => flat::prepare_alt_part(&mut host, scene)?,
            Unit::FrameFlat(scene) => flat_frame::frame_part(&mut host, scene, true)?,
            Unit::FramePrepare(scene) => flat_frame::frame_part(&mut host, scene, false)?,
            Unit::BenchTiles(u) => bench_blocks::bench_tiles_part(&mut host, u)?,
            Unit::BenchSecond(u) => bench_second::bench_second_part(&mut host, u)?,
            Unit::FlushApart(u) => flush_overlap::flush_apart_part(&mut host, u)?,
            Unit::BenchPaced(u) => flush_overlap::bench_paced_part(&mut host, u)?,
            Unit::ImageCover(u) => image_cover::image_cover_part(&mut host, u)?,
            Unit::SharedLevels(u) => shared_levels::blocks::shared_levels_part(&mut host, u)?,
            #[cfg(feature = "baselines")]
            Unit::Baselines(u) => super::baselines::baselines_part(&mut host, u)?,
            #[cfg(not(feature = "baselines"))]
            Unit::Baselines(_) => return Err(super::BASELINES_NEEDS_FEATURE.to_string()),
            Unit::FrameFlatMetal(scene) => flat_metal::frame_metal_part(&mut host, scene, true)?,
            Unit::FramePrepareMetal(scene) => {
                flat_metal::frame_metal_part(&mut host, scene, false)?
            }
            Unit::FrameChainsBase(scene) => {
                flat_metal::chains::chains_part(&mut host, scene, false)?
            }
            Unit::FrameChainsPlus(scene) => {
                flat_metal::chains::chains_part(&mut host, scene, true)?
            }
            Unit::FrameGpuFlatMetal(scene) => flat_metal::gpuflat::gpuflat_part(&mut host, scene)?,
            #[cfg(feature = "app-blocks")]
            Unit::TileCopy => super::app_counts::tile_copy_part(&mut host)?,
            #[cfg(not(feature = "app-blocks"))]
            Unit::TileCopy => return Err(super::TILE_COPY_NEEDS_FEATURE.to_string()),
            #[cfg(feature = "app-blocks")]
            Unit::Text(u) => super::app_text::text_part(&mut host, u)?,
            #[cfg(not(feature = "app-blocks"))]
            Unit::Text(_) => return Err(super::TEXT_NEEDS_FEATURE.to_string()),
            #[cfg(feature = "app-blocks")]
            Unit::FirstHeavy(u) => super::first_heavy::first_heavy_part(&mut host, u)?,
            #[cfg(not(feature = "app-blocks"))]
            Unit::FirstHeavy(_) => return Err(super::FIRST_HEAVY_NEEDS_FEATURE.to_string()),
            #[cfg(feature = "app-blocks")]
            Unit::Game(u) => super::game::game_part(&mut host, u)?,
            #[cfg(not(feature = "app-blocks"))]
            Unit::Game(_) => return Err(super::GAME_NEEDS_FEATURE.to_string()),
            #[cfg(feature = "app-blocks")]
            Unit::Windows(u) => super::windows::windows_part(&mut host, u)?,
            #[cfg(not(feature = "app-blocks"))]
            Unit::Windows(_) => return Err(super::WINDOWS_NEEDS_FEATURE.to_string()),
            #[cfg(feature = "app-blocks")]
            Unit::Cards(u) => super::cards::cards_part(&mut host, u)?,
            #[cfg(not(feature = "app-blocks"))]
            Unit::Cards(_) => return Err(super::CARDS_NEEDS_FEATURE.to_string()),
            #[cfg(all(feature = "app-blocks", feature = "baselines"))]
            Unit::TextBaselines(u) => super::app_text_baselines::text_baselines_part(&mut host, u)?,
            #[cfg(not(all(feature = "app-blocks", feature = "baselines")))]
            Unit::TextBaselines(_) => {
                return Err(super::TEXT_BASELINES_NEEDS_FEATURES.to_string());
            }
        }
    }
    let _ = profile::set_standard_policy();
    items.push((
        "measuring_thread_time_constraint_at_end".to_string(),
        tc_show(&profile::time_constraint()),
    ));
    Ok(RunOutput {
        blocks: host.blocks,
        items,
        flags: Vec::new(),
        names: Vec::new(),
        readback: None,
        trace: host.tracer,
    })
}
