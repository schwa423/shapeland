// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The command-line host: the measuring thread's profile per block, the
//! b2b loop and the paced sleep, the per-sample reads around each timed
//! frame, and the calibration probes.

use std::hint::black_box;
use std::time::{Duration, Instant};

use objc2::rc::autoreleasepool;
use spinext_metal::metal::Device;

use super::gpu_probe::{GpuProbe, WorkFactor};
use super::grid::{Action, Grid, GridState, after, missed_slot, next_action, probe_slots_in};
use super::{BlockResult, FrameObs, Params, ProbeObs, ProbeWhen, Profile, Unit, paced, stages};
use crate::profile::{self, PolicyReadback, QosClass, TimeConstraint, Timebase, Workgroup};
use crate::{Item, Unavailable};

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
}

/// [`Frames`] from a closure, with no setup.
pub(super) struct FrameFn<F>(pub F);

impl<F: FnMut() -> Result<FrameOut, String>> Frames for FrameFn<F> {
    fn frame(&mut self) -> Result<FrameOut, String> {
        (self.0)()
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

/// The host of one run's blocks, on the measuring thread.
pub(super) struct Host<'w> {
    pub params: Params,
    profile: Profile,
    tb: Timebase,
    display_period_ns: u64,
    factor: WorkFactor,
    probe: Option<GpuProbe>,
    workgroup: Option<&'w Workgroup>,
    pub blocks: Vec<BlockResult>,
}

impl Host<'_> {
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

    /// One timed frame with the per-sample reads around it.
    fn observe(
        &self,
        frames: &mut dyn Frames,
        paced: bool,
        sample: u32,
    ) -> Result<FrameObs, String> {
        let cpu_start = profile::cpu_number().ok();
        let process_start = if paced {
            profile::process_cpu_time().ok()
        } else {
            None
        };
        let c0 = profile::thread_cpu_ns().ok();
        let wall_start = now();
        let out = autoreleasepool(|_| frames.frame())?;
        let wall_end = now();
        let c1 = profile::thread_cpu_ns().ok();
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
            thread_cpu_ns: c0.zip(c1).map(|(a, b)| b.saturating_sub(a)),
            cpu_start,
            cpu_end,
            process_start,
            process_end,
            gpu: out.gpu,
        })
    }

    /// Runs one block: the profile for its period, the probe before, the
    /// warm-up and `samples` timed frames at `pace`, the probe after, the
    /// profile read back, the standard policy again. `items` are the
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
        let period_ns = match pace {
            Pace::B2b => self.display_period_ns,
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
            (Profile::V2, Pace::Paced { .. }, Some(w)) => Some(w.join()),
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
                for i in 0..samples {
                    frames.setup()?;
                    obs.push(self.observe(frames, false, i as u32)?);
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
                            let o = self.observe(frames, true, sample)?;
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
        }
        let p1 = profile::process_cpu_time().ok();
        probes.push(self.probe(ProbeWhen::After, 0)?);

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
    /// The measuring thread's items.
    pub items: Vec<(String, String)>,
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
        blocks: Vec::new(),
    };
    for unit in units {
        match unit {
            Unit::Flush => stages::flush_part(&mut host)?,
            Unit::Render(scene) => stages::render_part(&mut host, scene)?,
            Unit::StagePaced => stages::stage_paced_part(&mut host)?,
            Unit::Paced(scene) => paced::paced_full(&mut host, scene)?,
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
    })
}
