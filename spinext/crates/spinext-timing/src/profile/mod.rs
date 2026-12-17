// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The measuring thread's profile (design/009, "The thread profile") and
//! the core-type observations beside it.
//!
//! Each part is applied and read back on its own:
//!
//! - quality of service: [`set_qos_self`], [`qos_self`];
//! - the time-constraint policy: [`set_time_constraint`],
//!   [`time_constraint`]; leaving it: [`set_standard_policy`], read back by
//!   [`time_constraint`] (the default) and [`timeshare`];
//! - a workgroup interval: [`Workgroup::create`], [`Workgroup::join`],
//!   [`Membership::interval_start`], [`Membership::interval_finish`],
//!   [`Membership::leave`]; membership is read back by joining a second
//!   workgroup, which the system refuses (`EALREADY`) while the thread is
//!   a member of one it does not nest with;
//! - the process activity: [`Activity::begin`], read back by
//!   [`activity_assertions`].
//!
//! Observations: [`cpu_number`] (the calling thread's CPU), [`core_map`]
//! (CPU to core type, from the device tree), [`perflevel_counts`] (the
//! kernel's P and E CPU counts), [`process_cpu_time`] (the process's CPU
//! time and its part on P cores), [`rusage_self_cpu_ns`] (the same total
//! by `getrusage`, a check of the units), [`thread_cpu_ns`], [`now_ticks`],
//! [`timebase`].
//!
//! On macOS these call the system; elsewhere each returns
//! [`Unavailable`]. The types and parsers here are plain Rust on every
//! host.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use crate::{Item, Unavailable};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;

#[cfg(not(target_os = "macos"))]
mod other;
#[cfg(not(target_os = "macos"))]
pub use other::*;

/// A CPU's core type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CoreType {
    /// A performance core (the device tree's `cluster-type` "P").
    P,
    /// An efficiency core (`cluster-type` "E").
    E,
}

impl fmt::Display for CoreType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            CoreType::P => "P",
            CoreType::E => "E",
        })
    }
}

impl FromStr for CoreType {
    type Err = Unavailable;
    fn from_str(s: &str) -> Result<Self, Unavailable> {
        match s {
            "P" => Ok(CoreType::P),
            "E" => Ok(CoreType::E),
            _ => Err(Unavailable::new(format!("not a core type: {s:?}"))),
        }
    }
}

/// The core type a device tree `cluster-type` property's bytes name: its
/// first byte `P` or `E` (the property is a short string such as `"P\0"`);
/// `None` otherwise.
///
/// ```
/// use spinext_timing::profile::{parse_cluster_type, CoreType};
/// assert_eq!(parse_cluster_type(b"E\0"), Some(CoreType::E));
/// assert_eq!(parse_cluster_type(b""), None);
/// ```
pub fn parse_cluster_type(bytes: &[u8]) -> Option<CoreType> {
    match bytes.first()? {
        b'P' => Some(CoreType::P),
        b'E' => Some(CoreType::E),
        _ => None,
    }
}

/// The CPU to core-type map: for each CPU number (the device tree's
/// `logical-cpu-id`), its core type.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CoreMap {
    /// Core type by CPU number.
    pub cpus: BTreeMap<u32, CoreType>,
}

impl CoreMap {
    /// The core type of `cpu`, if the map has it.
    pub fn core_type(&self, cpu: u32) -> Option<CoreType> {
        self.cpus.get(&cpu).copied()
    }

    /// The number of P and of E CPUs, in that order.
    pub fn counts(&self) -> (u32, u32) {
        let p = self.cpus.values().filter(|&&c| c == CoreType::P).count() as u32;
        (p, self.cpus.len() as u32 - p)
    }
}

impl fmt::Display for CoreMap {
    /// `cpu:type` pairs separated by spaces, in CPU order, as `0:E 1:E 2:P`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut first = true;
        for (cpu, t) in &self.cpus {
            if !first {
                f.write_str(" ")?;
            }
            first = false;
            write!(f, "{cpu}:{t}")?;
        }
        Ok(())
    }
}

/// A quality-of-service class (the SDK's `sys/qos.h`, `qos_class_t`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QosClass {
    /// `QOS_CLASS_USER_INTERACTIVE`, 0x21.
    UserInteractive,
    /// `QOS_CLASS_USER_INITIATED`, 0x19.
    UserInitiated,
    /// `QOS_CLASS_DEFAULT`, 0x15.
    Default,
    /// `QOS_CLASS_UTILITY`, 0x11.
    Utility,
    /// `QOS_CLASS_BACKGROUND`, 0x09.
    Background,
    /// `QOS_CLASS_UNSPECIFIED`, 0x00.
    Unspecified,
    /// A value the header does not name.
    Other(u32),
}

impl QosClass {
    /// The class's `qos_class_t` value.
    pub fn raw(self) -> u32 {
        match self {
            QosClass::UserInteractive => 0x21,
            QosClass::UserInitiated => 0x19,
            QosClass::Default => 0x15,
            QosClass::Utility => 0x11,
            QosClass::Background => 0x09,
            QosClass::Unspecified => 0x00,
            QosClass::Other(v) => v,
        }
    }

    /// The class of a `qos_class_t` value.
    pub fn from_raw(v: u32) -> Self {
        match v {
            0x21 => QosClass::UserInteractive,
            0x19 => QosClass::UserInitiated,
            0x15 => QosClass::Default,
            0x11 => QosClass::Utility,
            0x09 => QosClass::Background,
            0x00 => QosClass::Unspecified,
            v => QosClass::Other(v),
        }
    }
}

impl fmt::Display for QosClass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            QosClass::UserInteractive => f.write_str("user-interactive"),
            QosClass::UserInitiated => f.write_str("user-initiated"),
            QosClass::Default => f.write_str("default"),
            QosClass::Utility => f.write_str("utility"),
            QosClass::Background => f.write_str("background"),
            QosClass::Unspecified => f.write_str("unspecified"),
            QosClass::Other(v) => write!(f, "0x{v:x}"),
        }
    }
}

/// The Mach timebase: `ticks * numer / denom` nanoseconds
/// (`mach_timebase_info`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timebase {
    /// The numerator.
    pub numer: u32,
    /// The denominator.
    pub denom: u32,
}

impl Timebase {
    /// `ns` nanoseconds in ticks, rounded down: `ns * denom / numer`,
    /// computed in 128 bits and saturated to `u64`.
    ///
    /// ```
    /// use spinext_timing::profile::Timebase;
    /// let tb = Timebase { numer: 125, denom: 3 };
    /// assert_eq!(tb.ns_to_ticks(8_333_333), 199_999);
    /// ```
    pub fn ns_to_ticks(self, ns: u64) -> u64 {
        let t = ns as u128 * self.denom as u128 / self.numer as u128;
        t.min(u64::MAX as u128) as u64
    }

    /// `ticks` in nanoseconds, rounded down: `ticks * numer / denom`,
    /// computed in 128 bits and saturated to `u64`.
    pub fn ticks_to_ns(self, ticks: u64) -> u64 {
        let t = ticks as u128 * self.numer as u128 / self.denom as u128;
        t.min(u64::MAX as u128) as u64
    }
}

/// A time-constraint policy (`mach/thread_policy.h`,
/// `thread_time_constraint_policy`), in Mach absolute time units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimeConstraint {
    /// The nominal time between processing arrivals.
    pub period: u32,
    /// The computation time needed each period.
    pub computation: u32,
    /// The maximum time from a period's start to the computation's end.
    pub constraint: u32,
    /// Whether the computation may be interrupted.
    pub preemptible: bool,
}

impl TimeConstraint {
    /// The harness's policy for a frame period of `period` ticks
    /// (design/009, "Production-like profile"): constraint = period,
    /// computation = half the period (rounded down), preemptible.
    ///
    /// ```
    /// use spinext_timing::profile::TimeConstraint;
    /// let p = TimeConstraint::for_period(200_000);
    /// assert_eq!((p.computation, p.constraint, p.preemptible), (100_000, 200_000, true));
    /// ```
    pub fn for_period(period: u32) -> Self {
        TimeConstraint {
            period,
            computation: period / 2,
            constraint: period,
            preemptible: true,
        }
    }
}

impl fmt::Display for TimeConstraint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "period {} computation {} constraint {} preemptible {}",
            self.period, self.computation, self.constraint, self.preemptible
        )
    }
}

/// A policy as `thread_policy_get` returns it: the value and whether it
/// is the default (the thread does not have the policy set).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PolicyReadback<T> {
    /// The policy's value.
    pub value: T,
    /// `thread_policy_get`'s `get_default` out-parameter: true when the
    /// value is the default rather than one set on the thread.
    pub is_default: bool,
}

/// The process's CPU time from `proc_pid_rusage(RUSAGE_INFO_V6)`, in
/// nanoseconds: user and system time in total and on P cores.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProcessCpuTime {
    /// `ri_user_time`.
    pub user_ns: u64,
    /// `ri_system_time`.
    pub system_ns: u64,
    /// `ri_user_ptime`: user time on P cores.
    pub user_p_ns: u64,
    /// `ri_system_ptime`: system time on P cores.
    pub system_p_ns: u64,
}

impl ProcessCpuTime {
    /// User plus system time.
    pub fn total_ns(&self) -> u64 {
        self.user_ns + self.system_ns
    }

    /// User plus system time on P cores.
    pub fn p_ns(&self) -> u64 {
        self.user_p_ns + self.system_p_ns
    }

    /// The P-core share of the CPU time spent between `earlier` and
    /// `self`: `(self.p_ns() - earlier.p_ns()) / (self.total_ns() -
    /// earlier.total_ns())`; `None` when no CPU time was spent between
    /// them or a counter went backwards.
    ///
    /// ```
    /// use spinext_timing::profile::ProcessCpuTime;
    /// let a = ProcessCpuTime { user_ns: 100, system_ns: 0, user_p_ns: 50, system_p_ns: 0 };
    /// let b = ProcessCpuTime { user_ns: 300, system_ns: 100, user_p_ns: 290, system_p_ns: 60 };
    /// assert_eq!(b.p_share_since(&a), Some(1.0));
    /// ```
    pub fn p_share_since(&self, earlier: &ProcessCpuTime) -> Option<f64> {
        let total = self.total_ns().checked_sub(earlier.total_ns())?;
        let p = self.p_ns().checked_sub(earlier.p_ns())?;
        if total == 0 {
            return None;
        }
        Some(p as f64 / total as f64)
    }
}

/// `NSActivityUserInitiated` (`Foundation/NSProcessInfo.h`):
/// `0x00FFFFFF | NSActivityIdleSystemSleepDisabled`.
pub const ACTIVITY_USER_INITIATED: u64 = 0x00FF_FFFF | (1 << 20);
/// `NSActivityLatencyCritical`: `0xFF00000000`.
pub const ACTIVITY_LATENCY_CRITICAL: u64 = 0xFF_0000_0000;
/// `NSActivityUserInteractive`: user-initiated and latency-critical, the
/// harness's activity.
pub const ACTIVITY_USER_INTERACTIVE: u64 = ACTIVITY_USER_INITIATED | ACTIVITY_LATENCY_CRITICAL;

/// The lines of `pmset -g assertions`' "Listed by owning process" section
/// that belong to `pid`: each line that starts, after spaces, with
/// `pid {pid}(`, trimmed.
///
/// ```
/// use spinext_timing::profile::parse_pmset_assertions;
/// let text = "Listed by owning process:\n   pid 42(x): [0x1] 00:00:01 PreventUserIdleSystemSleep named: \"r\"\n   pid 7(y): [0x2] UserIsActive named: \"s\"\n";
/// let lines = parse_pmset_assertions(text, 42);
/// assert_eq!(lines.len(), 1);
/// assert!(lines[0].contains("PreventUserIdleSystemSleep"));
/// ```
pub fn parse_pmset_assertions(text: &str, pid: u32) -> Vec<String> {
    let prefix = format!("pid {pid}(");
    text.lines()
        .map(str::trim)
        .filter(|l| l.starts_with(&prefix))
        .map(str::to_string)
        .collect()
}

/// The process's assertions as `pmset -g assertions` lists them (a child
/// process): the lines [`parse_pmset_assertions`] returns for this
/// process. An activity begun with [`ACTIVITY_USER_INTERACTIVE`] shows as
/// a `PreventUserIdleSystemSleep` assertion named with the activity's
/// reason, which is how the activity is read back.
pub fn activity_assertions() -> Item<Vec<String>> {
    let text = crate::state::run_command("pmset", &["-g", "assertions"])?;
    Ok(parse_pmset_assertions(&text, std::process::id()))
}
