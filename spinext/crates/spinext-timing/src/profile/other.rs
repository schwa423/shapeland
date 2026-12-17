// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The thread profile off macOS: every part and observation is
//! unavailable, with the same signatures as on macOS.

use std::marker::PhantomData;

use super::{CoreMap, PolicyReadback, ProcessCpuTime, QosClass, TimeConstraint, Timebase};
use crate::{Item, Unavailable};

fn not_macos<T>() -> Item<T> {
    Err(Unavailable::new("not macOS"))
}

/// Unavailable off macOS.
pub fn timebase() -> Item<Timebase> {
    not_macos()
}

/// Unavailable off macOS.
pub fn now_ticks() -> Item<u64> {
    not_macos()
}

/// Unavailable off macOS.
pub fn thread_cpu_ns() -> Item<u64> {
    not_macos()
}

/// Unavailable off macOS.
pub fn set_qos_self(_class: QosClass) -> Item<()> {
    not_macos()
}

/// Unavailable off macOS.
pub fn qos_self() -> Item<QosClass> {
    not_macos()
}

/// Unavailable off macOS.
pub fn set_time_constraint(_policy: &TimeConstraint) -> Item<()> {
    not_macos()
}

/// Unavailable off macOS.
pub fn time_constraint() -> Item<PolicyReadback<TimeConstraint>> {
    not_macos()
}

/// Unavailable off macOS.
pub fn set_standard_policy() -> Item<()> {
    not_macos()
}

/// Unavailable off macOS.
pub fn timeshare() -> Item<PolicyReadback<bool>> {
    not_macos()
}

/// A workgroup interval; none can be created off macOS.
pub struct Workgroup {
    _never: std::convert::Infallible,
}

impl Workgroup {
    /// Unavailable off macOS.
    pub fn create(_name: &str) -> Item<Workgroup> {
        not_macos()
    }

    /// Unreachable: no `Workgroup` exists off macOS.
    pub fn join(&self) -> Item<Membership<'_>> {
        not_macos()
    }

    /// Unreachable: no `Workgroup` exists off macOS.
    pub fn max_parallel_threads(&self) -> i32 {
        0
    }
}

/// A workgroup membership; none exists off macOS.
pub struct Membership<'a> {
    _wg: &'a Workgroup,
    _not_send: PhantomData<*const ()>,
}

impl Membership<'_> {
    /// Unreachable: no `Membership` exists off macOS.
    pub fn interval_start(&self, _start: u64, _deadline: u64) -> Item<()> {
        not_macos()
    }

    /// Unreachable: no `Membership` exists off macOS.
    pub fn interval_finish(&self) -> Item<()> {
        not_macos()
    }

    /// Unreachable: no `Membership` exists off macOS.
    pub fn leave(self) {}
}

/// A process activity; none can be begun off macOS.
pub struct Activity {
    _never: std::convert::Infallible,
}

impl Activity {
    /// Unavailable off macOS.
    pub fn begin(_options: u64, _reason: &str) -> Item<Activity> {
        not_macos()
    }

    /// Unreachable: no `Activity` exists off macOS.
    pub fn options(&self) -> u64 {
        0
    }

    /// Unreachable: no `Activity` exists off macOS.
    pub fn end(self) {}
}

/// Unavailable off macOS.
pub fn cpu_number() -> Item<u32> {
    not_macos()
}

/// Unavailable off macOS.
pub fn perflevel_counts() -> Item<(u32, u32)> {
    not_macos()
}

/// Unavailable off macOS.
pub fn core_map() -> Item<CoreMap> {
    not_macos()
}

/// Unavailable off macOS.
pub fn process_cpu_time() -> Item<ProcessCpuTime> {
    not_macos()
}

/// Unavailable off macOS.
pub fn rusage_self_cpu_ns() -> Item<u64> {
    not_macos()
}
